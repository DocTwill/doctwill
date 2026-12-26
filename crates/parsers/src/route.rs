//! What a file is: its content first, its name second.
//!
//! One place decides for `load`, `ingest`, `convert` and the command line. A
//! signature at the start of the file wins over the name. Text without a
//! signature keeps a name that says text, and is told apart by its content
//! when the name is missing, unknown or says a binary format. An encrypted
//! Office package has no visible directory until its verifier succeeds.
use doctwill_core::{Error, Format, Limits, Result};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};
use std::{borrow::Cow, path::Path};

/// The reader to use and, when the name points elsewhere, what to tell the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub format: Format,
    pub notice: Option<String>,
}

/// Text formats are told apart on at most this much of the start.
const SAMPLE: usize = 64 << 10;
/// Compound file directories are searched this far, no further.
const ENTRIES: usize = 4096;

/// What the bytes themselves show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    Proven(Format),
    /// A collection of other files rather than one document.
    Archive(&'static str),
    /// A container of a kind no reader here takes.
    Foreign(&'static str),
    /// An Office file that needs a password.
    Encrypted,
    Text,
    Binary,
    Empty,
}

/// Decide the format of `data`, whose file name is `name` (it may be empty).
pub fn route(name: &Path, data: &[u8]) -> Result<Route> {
    input(name, data, Limits::default()).map(|(route, _)| route)
}

#[doc(hidden)]
pub fn input(name: &Path, data: &[u8], limits: Limits) -> Result<(Route, Option<Vec<u8>>)> {
    doctwill_core::reading("file type", || identify(name, data, limits, true))
}

// Only the text reader can recover an unfinished drawing. PNG export
// needs the original signature, including in its error diagnostics.
pub(super) fn for_export(data: &[u8], limits: Limits) -> Result<Route> {
    doctwill_core::reading("file type", || identify(Path::new(""), data, limits, false))
        .map(|(route, _)| route)
}

fn identify(
    name: &Path,
    data: &[u8],
    limits: Limits,
    recover: bool,
) -> Result<(Route, Option<Vec<u8>>)> {
    // Uncompressed SVG uses the XML reader. A gzip-compressed drawing
    // has a binary signature of its own.
    let detected = Format::detect(name).ok();
    let named = detected
        .filter(|f| *f != Format::Svg || data.is_empty() || data.starts_with(&[0x1f, 0x8b]));
    let file = name
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty());
    let mut package = None;
    let found = match signature(data, named) {
        // A C program that holds an icon is a picture only by its name.
        Content::Proven(Format::Xbm | Format::Xpm)
            if file.is_some() && !named.is_some_and(Format::is_picture) =>
        {
            Content::Text
        }
        found => found,
    };
    // A raw byte stream has no extension to choose the workbook reader
    // when the ordinary container directory cannot be read.
    if recover
        && named.is_none()
        && found == Content::Binary
        && let Some(repaired) = crate::xls_transfer::repair(data, limits)?
    {
        return Ok((plain(Some(repaired.format)), None));
    }
    let content = match found {
        Content::Encrypted if matches!(named, Some(Format::Pbix | Format::Pbit)) => {
            return Err(crate::powerbi::protected());
        }
        Content::Text
            if matches!(
                named,
                Some(Format::Pbip | Format::Pbir | Format::Bim | Format::Tmdl)
            ) =>
        {
            return Ok((plain(named), None));
        }
        Content::Encrypted => {
            if let Some(clear) = crate::xls_package::open(data, limits)?
                && clear.starts_with(b"PK\x03\x04")
                && let kind @ Content::Proven(Format::Xlsx | Format::Xlsm) = zip(&clear, None)
            {
                package = Some(clear);
                kind
            } else {
                Content::Encrypted
            }
        }
        // A name that says text needs no further look at text. RTF alone has a first word of its own.
        Content::Text
            if named.is_some_and(textual) && !(named == Some(Format::Rtf) && !rich(data)) =>
        {
            return Ok((plain(named), None));
        }
        Content::Text => match text_format(data, detected, recover)
            .or_else(|| text_format(filled(data)?, detected, recover))
        {
            Some(format) => Content::Proven(format),
            None => Content::Binary,
        },
        Content::Proven(Format::Xls) => {
            // A web page can print the records of a workbook without the file around them.
            package = crate::xls_flat::settle(data)
                .filter(|file| file.len() + 16 <= limits.max_archive_bytes);
            Content::Proven(Format::Xls)
        }
        other => other,
    };
    let route = match content {
        Content::Proven(found) => Ok(match named {
            Some(said) if family(said) == family(found) => plain(Some(said)),
            Some(said) => Route {
                format: found,
                notice: Some(format!(
                    "{} is {}, not {}: read as {}.",
                    file.as_deref().unwrap_or("The file"),
                    describe(found),
                    describe(said),
                    describe(found)
                )),
            },
            None => plain(Some(found)),
        }),
        // A package without the parts we look for may still be the named
        // document, damaged or written by an unusual tool; its reader decides.
        Content::Archive("ZIP") if named.is_some_and(packaged) => Ok(plain(named)),
        Content::Archive(kind) => Err(Error::Unsupported(format!(
            "{} is a {kind} archive of other files. Read them as a batch",
            file.as_deref().unwrap_or("the input")
        ))),
        Content::Foreign(kind) => Err(Error::Unsupported(format!(
            "{} is {kind}, which DocTwill does not read",
            file.as_deref().unwrap_or("the input")
        ))),
        Content::Encrypted => Err(Error::Invalid(format!(
            "{} is protected by a password. Save a copy without the password and read that",
            file.as_deref().unwrap_or("the file")
        ))),
        // The name's reader reports what is wrong with a damaged file best.
        Content::Binary | Content::Empty => match named {
            Some(said) if content == Content::Binary && unknown(said, data) => {
                Err(Error::Invalid(format!(
                    "{} is not {}, and its content is in no format that DocTwill reads",
                    file.as_deref().unwrap_or("the file"),
                    describe(said)
                )))
            }
            Some(said) => Ok(plain(Some(said))),
            None if content == Content::Empty => Ok(plain(Some(Format::Txt))),
            None => Err(Error::Unsupported(match name.extension() {
                Some(ext) => ext.to_string_lossy().to_ascii_lowercase(),
                None => format!(
                    "{} is not in a format DocTwill reads",
                    file.as_deref().unwrap_or("the input")
                ),
            })),
        },
        Content::Text => unreachable!("text is resolved above"),
    }?;
    Ok((route, package))
}

/// The kind of archive `data` is, when it is a collection of other files.
pub fn archive(data: &[u8]) -> Option<&'static str> {
    match signature(data, None) {
        Content::Archive(kind) => Some(kind),
        _ => None,
    }
}

fn plain(format: Option<Format>) -> Route {
    Route {
        format: format.unwrap_or(Format::Txt),
        notice: None,
    }
}

/// Formats whose files are text, and whose reader takes any text.
fn textual(format: Format) -> bool {
    use Format::*;
    matches!(
        format,
        Txt | Md | Csv | Tsv | Json | Jsonl | Html | Xml | Eml | Rtf | Dxf
    )
}

/// Whether data under the name of an old Office format has nothing of one: neither a compound file
/// nor the first number of a file from before those. What is left of a cut file is still told apart
/// by its reader. The workbooks that are text are known by their first words.
fn unknown(said: Format, data: &[u8]) -> bool {
    use Format::*;
    matches!(said, Slk | Dif | Gnumeric)
        || matches!(said, Doc | Xls | Ppt | Pps)
            && data.len() >= 8
            && !data.starts_with(b"\xd0\xcf\x11\xe0")
            && !matches!(
                u16_at(data, 0),
                Some(0x0009 | 0x0209 | 0x0409 | 0x0809 | 0xa59b | 0xa5db)
            )
}

/// Whether this is for the reader of RTF: with the start of its text, or with its words alone, as in
/// a file that lost its start.
fn rich(data: &[u8]) -> bool {
    let start = data.iter().position(|&byte| byte == b'{');
    let head = &data[..data.len().min(SAMPLE)];
    start.is_some_and(|at| at <= 64 && data[at..].starts_with(b"{\\rtf"))
        || head.windows(4).any(|word| word == b"\\par")
}

/// Formats stored as ZIP packages.
fn packaged(format: Format) -> bool {
    use Format::*;
    matches!(
        format,
        Docx | Pptx | Xlsx | Xlsm | Odt | Odp | Ods | Pbix | Pbit | Pbip
    )
}

/// Formats of Excel and of Word, whose names programs give to web pages and plain text too.
fn workbook(format: Format) -> bool {
    matches!(format, Format::Xls | Format::Xlsx | Format::Xlsm)
}

fn document(format: Format) -> bool {
    matches!(format, Format::Doc | Format::Docx)
}

/// Formats that one reader takes, so the name may choose between them.
fn family(format: Format) -> Format {
    match format {
        Format::Pps => Format::Ppt,
        Format::Xlsm => Format::Xlsx,
        other => other,
    }
}

/// Whether a file of this format is read as a workbook, whose passages name the places of their cells.
#[doc(hidden)]
pub fn is_workbook(format: Format) -> bool {
    use Format::*;
    matches!(format, Xlsx | Xlsm | Slk | Dif | Gnumeric)
}

/// The short name of a format, as `Document.metadata` spells it.
pub fn label(format: Format) -> &'static str {
    use Format::*;
    match format {
        Txt => "txt",
        Md => "md",
        Csv => "csv",
        Tsv => "tsv",
        Json => "json",
        Jsonl => "jsonl",
        Pdf => "pdf",
        Docx => "docx",
        Pptx => "pptx",
        Xlsx => "xlsx",
        Xlsm => "xlsm",
        Pbix => "pbix",
        Pbit => "pbit",
        Pbip => "pbip",
        Pbir => "pbir",
        Bim => "bim",
        Tmdl => "tmdl",
        Doc => "doc",
        Ppt => "ppt",
        Pps => "pps",
        Xls => "xls",
        Slk => "slk",
        Dif => "dif",
        Gnumeric => "gnumeric",
        Dxf => "dxf",
        Dwg => "dwg",
        Html => "html",
        Xml => "xml",
        Odt => "odt",
        Odp => "odp",
        Ods => "ods",
        Rtf => "rtf",
        Eml => "eml",
        Png => "png",
        Jpeg => "jpeg",
        Bmp => "bmp",
        Webp => "webp",
        Tiff => "tiff",
        Gif => "gif",
        Heic => "heic",
        Avif => "avif",
        Dib => "dib",
        Ico => "ico",
        Pnm => "pnm",
        Tga => "tga",
        Pcx => "pcx",
        Psd => "psd",
        Pict => "pict",
        Eps => "eps",
        Jp2 => "jp2",
        Jxl => "jxl",
        Jxr => "jxr",
        Emf => "emf",
        Wmf => "wmf",
        Svg => "svg",
        Sgi => "sgi",
        Ras => "ras",
        Xbm => "xbm",
        Xpm => "xpm",
        Xwd => "xwd",
        Wbmp => "wbmp",
        Qoi => "qoi",
        Hdr => "hdr",
        Exr => "exr",
        Dpx => "dpx",
        Cin => "cin",
        Fits => "fits",
        Dds => "dds",
        Iff => "iff",
        Gem => "gem",
        Pix => "pix",
        Pgx => "pgx",
        Pic => "pic",
        Pcd => "pcd",
        Cals => "cals",
        Jbig2 => "jbig2",
        Dcm => "dcm",
    }
}

/// A name for people.
pub fn describe(format: Format) -> &'static str {
    use Format::*;
    match format {
        Txt => "plain text",
        Md => "Markdown",
        Csv => "CSV",
        Tsv => "TSV",
        Json => "JSON",
        Jsonl => "JSON Lines",
        Pdf => "PDF",
        Docx => "a Word document (DOCX)",
        Pptx => "a PowerPoint presentation (PPTX)",
        Xlsx => "an Excel workbook (XLSX)",
        Xlsm => "an Excel workbook with macros (XLSM)",
        Pbix => "a Power BI report (PBIX)",
        Pbit => "a Power BI template (PBIT)",
        Pbip => "a Power BI project (PBIP)",
        Pbir => "a Power BI report definition (PBIR)",
        Bim => "a tabular model (BIM)",
        Tmdl => "a tabular model definition (TMDL)",
        Doc => "a Word 97-2003 document (DOC)",
        Ppt => "a PowerPoint 97-2003 presentation (PPT)",
        Pps => "a PowerPoint 97-2003 show (PPS)",
        Xls => "an Excel 97-2003 workbook (XLS)",
        Slk => "a SYLK workbook (SLK)",
        Dif => "a DIF table",
        Gnumeric => "a Gnumeric workbook",
        Dxf => "a DXF drawing",
        Dwg => "a DWG drawing",
        Html => "HTML",
        Xml => "XML",
        Odt => "an OpenDocument text (ODT)",
        Odp => "an OpenDocument presentation (ODP)",
        Ods => "an OpenDocument spreadsheet (ODS)",
        Rtf => "RTF",
        Eml => "an e-mail message (EML)",
        Png => "a PNG picture",
        Jpeg => "a JPEG picture",
        Bmp => "a BMP picture",
        Webp => "a WebP picture",
        Tiff => "a TIFF picture",
        Gif => "a GIF picture",
        Heic => "a HEIC picture",
        Avif => "an AVIF picture",
        Dib => "a DIB picture",
        Ico => "an ICO picture",
        Pnm => "a PNM picture",
        Tga => "a TGA picture",
        Pcx => "a PCX picture",
        Psd => "a PSD picture",
        Pict => "a PICT picture",
        Eps => "an EPS picture",
        Jp2 => "a JPEG 2000 picture",
        Jxl => "a JPEG XL picture",
        Jxr => "a JPEG XR picture",
        Emf => "an EMF picture",
        Wmf => "a WMF picture",
        Svg => "an SVG drawing",
        Sgi => "an SGI picture",
        Ras => "a Sun raster picture",
        Xbm => "an XBM picture",
        Xpm => "an XPM picture",
        Xwd => "an XWD screen dump",
        Wbmp => "a WBMP picture",
        Qoi => "a QOI picture",
        Hdr => "a Radiance HDR picture",
        Exr => "an OpenEXR picture",
        Dpx => "a DPX film scan",
        Cin => "a Cineon film scan",
        Fits => "a FITS picture",
        Dds => "a DDS picture",
        Iff => "an IFF picture",
        Gem => "a GEM picture",
        Pix => "an Alias PIX picture",
        Pgx => "a PGX picture",
        Pic => "a PC Paint picture",
        Pcd => "a Kodak Photo CD picture",
        Cals => "a CALS raster",
        Jbig2 => "a JBIG2 picture",
        Dcm => "a DICOM picture",
    }
}

fn signature(data: &[u8], named: Option<Format>) -> Content {
    use Format::*;
    if data.is_empty() {
        return Content::Empty;
    }
    let head = &data[..data.len().min(1024)];
    // Offset zero first: a ZIP that stores a PDF has `%PDF-` near its start.
    if data.starts_with(b"PK\x03\x04") || data.starts_with(b"PK\x05\x06") {
        return zip(data, named);
    }
    if data.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        return compound(data);
    }
    if crate::xls_flat::begins(data) {
        return Content::Proven(Xls);
    }
    if early_word(data) {
        return Content::Proven(Doc);
    }
    if let Some(kind) = early(data) {
        return Content::Foreign(kind);
    }
    // A download can stop in the signature. When the name agrees,
    // the surviving prefix alone is no evidence of a plain text file.
    if data.len() < 8 && named.is_some_and(|format| fragment(format, data)) {
        return Content::Binary;
    }
    for (magic, format) in [(&b"%PDF-"[..], Pdf), (b"AutoCAD Binary DXF\r\n\x1a\0", Dxf)] {
        if data.starts_with(magic) {
            return Content::Proven(format);
        }
    }
    let picture =
        crate::pictures::identify(data).filter(|f| *f != Svg || data.starts_with(&[0x1f, 0x8b]));
    if let Some(format) = picture
        && !matches!(
            format,
            Pnm | Pict | Tga | Jxl | Wbmp | Xbm | Xpm | Gem | Pix | Pic
        )
    {
        return Content::Proven(format);
    }
    if data.len() >= 12 && &data[4..8] == b"ftyp" {
        return Content::Foreign("a video or other media file");
    }
    if drawing(data) {
        return Content::Proven(Dwg);
    }
    if data.starts_with(b"\x1f\x8b") && crate::markup::workbooks::packed(data) {
        return Content::Proven(Gnumeric);
    }
    for (magic, kind) in [
        (&b"\x1f\x8b"[..], "gzip"),
        (b"7z\xbc\xaf\x27\x1c", "7-Zip"),
        (b"Rar!\x1a\x07", "RAR"),
        (b"\xfd7zXZ\0", "xz"),
    ] {
        if data.starts_with(magic) {
            return Content::Archive(kind);
        }
    }
    if data.len() > 262 && &data[257..262] == b"ustar" {
        return Content::Archive("TAR");
    }
    // Readers accept a header after up to 1,024 bytes of other data.
    if memchr::memmem::find(head, b"%PDF-").is_some() {
        return Content::Proven(Pdf);
    }
    // Short or offset signatures cannot displace an archive, a PDF
    // with a prefix, or a text file that starts with a Netpbm-like label.
    if let Some(format) = picture
        && !(matches!(format, Pnm | Wbmp | Gem | Pix | Pic) && named.is_some_and(textual))
    {
        return Content::Proven(format);
    }
    let text = data
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(data)
        .trim_ascii_start();
    if text.starts_with(b"{\\rtf") {
        return Content::Proven(Rtf);
    }
    // DXF group 999 is a comment line paired with its value. Only the
    // complete section signature can contradict an explicit text name.
    if text.starts_with(b"999")
        && let Ok(head) = std::str::from_utf8(&text[..text.len().min(SAMPLE)])
        && dxf_text(head)
    {
        return Content::Proven(Dxf);
    }
    // No signature contradicts a name that says text, and its reader takes any text.
    if named.is_some_and(textual) {
        return Content::Text;
    }
    if named.is_none_or(Format::is_picture)
        && let Some(kind) = crate::pictures::foreign(data)
        && !data.starts_with(b"%!PS")
    {
        return Content::Foreign(kind);
    }
    // The first line of StarWriter for DOS is text, so a name that says text keeps the file.
    if data.starts_with(br".\\\ WRITER ") {
        return Content::Foreign("a StarWriter document");
    }
    if looks_like_text(&data[..data.len().min(SAMPLE)])
        || data.len() <= SAMPLE && filled(data).is_some_and(looks_like_text)
    {
        return Content::Text;
    }
    Content::Binary
}

/// A text without what DOS filled its last block with: the mark of the end, or zeros.
fn filled(data: &[u8]) -> Option<&[u8]> {
    let end = data.iter().rposition(|byte| !matches!(byte, 0 | 0x1a))? + 1;
    (1..1024)
        .contains(&(data.len() - end))
        .then_some(&data[..end])
}

/// Word 1 and 2 for Windows wrote their header without a compound file around it: a number of its own,
/// the version of the format, and where in the file the text begins and ends.
fn early_word(data: &[u8]) -> bool {
    let place = |at| u32_at(data, at).map(|place| place as usize);
    matches!(u16_at(data, 0), Some(0xa59b | 0xa5db))
        && matches!(u16_at(data, 2), Some(0x10..0x60))
        && matches!((place(0x18), place(0x1c)), (Some(start), Some(end))
            if (0x100..=end).contains(&start) && end <= data.len())
}

/// Office files from before the formats that are read here, and those of other office programs, by
/// their first bytes.
fn early(data: &[u8]) -> Option<&'static str> {
    const STARTS: [(&[u8], &str); 12] = [
        (b"\xed\xde\xad\x0b\x02\0", "a PowerPoint 2 presentation"),
        (b"\xed\xde\xad\x0b\x03\0", "a PowerPoint 3 presentation"),
        (b"\x0b\xad\xde\xed\0\0\0\x02", "a PowerPoint 2 presentation"),
        (b"\x0b\xad\xde\xed\0\0\0\x03", "a PowerPoint 3 presentation"),
        (b"\xfe\x32\0\0", "a Word 1 document for the Macintosh"),
        (b"\xfe\x34\0\0", "a Word 3 document for the Macintosh"),
        (b"\xfe\x37\0\x1c", "a Word 4 document for the Macintosh"),
        (b"\xfe\x37\0\x23", "a Word 5 document for the Macintosh"),
        (
            b"\x31\xbe\0\0\0\xab",
            "a Word for DOS or Windows Write document",
        ),
        (b"\x32\xbe\0\0\0\xab", "a Windows Write document"),
        (b"\0\0\x02\0\x04\x04", "a Lotus 1-2-3 worksheet"),
        (b"\0\0\x02\0\x06\x04", "a Lotus 1-2-3 worksheet"),
    ];
    if data.starts_with(b"\xffWPC") {
        // Its other files are macros, dictionaries, pictures and the like.
        return Some(match data.get(9) {
            Some(10 | 44 | 45) => "a WordPerfect document",
            _ => "a WordPerfect file",
        });
    }
    let known = STARTS.iter().find(|(start, _)| data.starts_with(start));
    known.map(|(_, kind)| *kind)
}

fn fragment(format: Format, data: &[u8]) -> bool {
    use Format::*;
    let signatures: &[&[u8]] = match format {
        Docx | Pptx | Xlsx | Xlsm | Odt | Ods | Odp => &[b"PK\x03\x04", b"PK\x05\x06"],
        Doc | Xls | Ppt | Pps => &[b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"],
        Dwg => &[b"AC10", b"AC1.", b"AC2.", b"MC0."],
        Pdf => &[b"%PDF-"],
        Bmp => &[b"BM"],
        Gif => &[b"GIF87a", b"GIF89a"],
        Jpeg => &[b"\xff\xd8\xff"],
        Tiff => &[b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"],
        Png => &[b"\x89PNG\r\n\x1a\n"],
        Webp => &[b"RIFF"],
        _ => return false,
    };
    signatures.iter().any(|magic| magic.starts_with(data))
}

/// The version code a DWG file opens with, followed by a NUL, including the early releases.
fn drawing(data: &[u8]) -> bool {
    const EARLY: [&[u8]; 7] = [
        b"AC1.40", b"AC1.50", b"AC2.10", b"AC2.21", b"AC2.22", b"MC0.0", b"AC1.2",
    ];
    let modern = data.len() > 6
        && data.starts_with(b"AC10")
        && data[4].is_ascii_digit()
        && data[5].is_ascii_digit()
        && data[6] == 0;
    modern
        || EARLY
            .iter()
            .any(|code| data.starts_with(code) && data.get(code.len()) == Some(&0))
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}
fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}
fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

/// The central directory of a ZIP file: where it starts, how many entries it
/// declares, and how far all stored offsets are shifted (data before the archive).
pub(crate) struct Directory {
    pub start: usize,
    pub entries: u64,
    shift: usize,
    end: usize,
}

pub(crate) fn directory(data: &[u8]) -> Option<Directory> {
    let floor = data.len().saturating_sub(22 + 65_535);
    let mut end = data.len().checked_sub(22)?;
    while data.get(end..end + 4)? != b"PK\x05\x06" {
        if end == floor {
            return None;
        }
        end -= 1;
    }
    let mut entries = u16_at(data, end + 10)? as u64;
    let mut size = u32_at(data, end + 12)? as u64;
    let mut offset = u32_at(data, end + 16)? as u64;
    let mut record = end;
    if (entries == 0xffff || size == 0xffff_ffff || offset == 0xffff_ffff)
        && end >= 20
        && data.get(end - 20..end - 16)? == b"PK\x06\x07"
    {
        let at = usize::try_from(u64_at(data, end - 12)?).ok()?;
        // APPNOTE 4.3.14: the fixed 56 bytes of the ZIP64 end record
        // must fit before its locator. Check the offset before any sum.
        let header = data.get(at..end - 20)?.get(..56)?;
        if header.starts_with(b"PK\x06\x06") {
            entries = u64_at(header, 32)?;
            size = u64_at(header, 40)?;
            offset = u64_at(header, 48)?;
            record = at;
        }
    }
    // A prefix before the archive (a polyglot, a self-extractor) shifts all offsets.
    let start = (record as u64).checked_sub(size)? as usize;
    let shift = start.checked_sub(usize::try_from(offset).ok()?)?;
    (data.get(start..start + 4) == Some(&b"PK\x01\x02"[..]) || entries == 0).then_some(Directory {
        start,
        entries,
        shift,
        end: end + 22 + u16_at(data, end + 20)? as usize,
    })
}

/// An intact ZIP stored in a member can have the last readable directory
/// in a cut package. A genuine prefix has no local header, or is a whole
/// earlier package with its own directory ending at this exact boundary.
pub(crate) fn embedded(data: &[u8], shift: u64) -> bool {
    if shift == 0 || !data.starts_with(b"PK\x03\x04") {
        return false;
    }
    let Some(first) = usize::try_from(shift).ok().and_then(|n| data.get(..n)) else {
        return true;
    };
    !directory(first).is_some_and(|d| d.shift == 0 && d.end == first.len() && d.entries > 0)
}

/// Visit the names of the central directory, in order, until `visit` says stop.
fn entries(data: &[u8], dir: &Directory, mut visit: impl FnMut(&[u8], usize) -> bool) {
    let mut at = dir.start;
    // The main part can follow the media in a large presentation.
    for _ in 0..dir.entries.min(crate::office::PACKAGE_ENTRIES as u64) {
        if data.get(at..at + 4) != Some(&b"PK\x01\x02"[..]) {
            return;
        }
        let (Some(name), Some(extra), Some(comment), Some(local)) = (
            u16_at(data, at + 28),
            u16_at(data, at + 30),
            u16_at(data, at + 32),
            u32_at(data, at + 42),
        ) else {
            return;
        };
        let Some(text) = data.get(at + 46..at + 46 + name as usize) else {
            return;
        };
        if !visit(text, local as usize + dir.shift) {
            return;
        }
        at += 46 + name as usize + extra as usize + comment as usize;
    }
}

/// The bytes of a stored (uncompressed) member, as the ODF `mimetype` must be.
fn stored(data: &[u8], local: usize, max: usize) -> Option<&[u8]> {
    if data.get(local..local + 4)? != b"PK\x03\x04" || u16_at(data, local + 8)? != 0 {
        return None;
    }
    let size = u32_at(data, local + 18)? as usize;
    let skip = 30 + u16_at(data, local + 26)? as usize + u16_at(data, local + 28)? as usize;
    data.get(local + skip..local + skip + size.min(max))
}

fn zip(data: &[u8], named: Option<Format>) -> Content {
    let Some(dir) = directory(data) else {
        // A damaged package keeps its name's reader, which names the damage.
        return Content::Binary;
    };
    if embedded(data, dir.shift as u64) {
        return Content::Binary;
    }
    let (mut word, mut slides, mut book, mut macros, mut binary) =
        (false, false, false, false, false);
    let (mut types, mut mime, mut opendocument) = (false, None, false);
    let mut power = crate::powerbi::Signature::default();
    entries(data, &dir, |name, local| {
        power.part(name);
        // OPC part names compare without ASCII case. Some ZIP writers
        // leave a Windows separator in the directory. Recognize the whole
        // document here, before batch ingestion can open its parts as files.
        let opc = |path: &[u8]| {
            name.len() == path.len()
                && name
                    .iter()
                    .zip(path)
                    .all(|(&a, &b)| a.eq_ignore_ascii_case(&b) || (a == b'\\' && b == b'/'))
        };
        match name {
            _ if opc(b"word/document.xml") => word = true,
            _ if opc(b"ppt/presentation.xml") => slides = true,
            _ if opc(b"xl/workbook.xml") => book = true,
            _ if opc(b"xl/workbook.bin") => binary = true,
            _ if opc(b"xl/vbaProject.bin") => macros = true,
            _ if opc(b"[Content_Types].xml") => types = true,
            b"content.xml" | b"META-INF/manifest.xml" => opendocument = true,
            b"mimetype" => mime = Some(stored(data, local, 128).unwrap_or_default()),
            _ => (),
        }
        // Stop as soon as the package type is certain. A name in the workbook
        // family chooses between XLSX and XLSM itself.
        let named_book = matches!(named, Some(Format::Xlsx | Format::Xlsm));
        !(word || slides || (book && (macros || named_book)))
    });
    if word {
        return Content::Proven(Format::Docx);
    }
    if slides {
        return Content::Proven(Format::Pptx);
    }
    if book {
        return Content::Proven(if macros { Format::Xlsm } else { Format::Xlsx });
    }
    if binary {
        return Content::Foreign("an Excel binary workbook (XLSB)");
    }
    if let Some(format) = power.identify(types, data, dir.entries) {
        return Content::Proven(format);
    }
    if let Some(mime) = mime {
        let mime = String::from_utf8_lossy(mime);
        let mime = mime.trim();
        for (prefix, format) in [
            ("application/vnd.oasis.opendocument.text", Format::Odt),
            (
                "application/vnd.oasis.opendocument.presentation",
                Format::Odp,
            ),
            (
                "application/vnd.oasis.opendocument.spreadsheet",
                Format::Ods,
            ),
        ] {
            if mime.starts_with(prefix) {
                return Content::Proven(format);
            }
        }
        return match mime {
            "application/epub+zip" => Content::Foreign("an EPUB book"),
            "" => Content::Binary,
            _ => Content::Foreign("an OpenDocument package of another kind"),
        };
    }
    if types {
        if dir.entries <= crate::office::PACKAGE_ENTRIES as u64
            && let Some(format) = crate::office::main::identify(data)
        {
            return Content::Proven(format);
        }
        return Content::Foreign("an Office package of another kind");
    }
    if opendocument {
        // OpenDocument without its `mimetype`: the name says which kind.
        return Content::Binary;
    }
    Content::Archive("ZIP")
}

/// A workbook directory restored at its original physical offsets.
pub(super) fn confirmed_book(data: &[u8]) -> Option<Format> {
    if data.starts_with(crate::xls_transfer::CFB) {
        return (data.len().is_multiple_of(512) && compound(data) == Content::Proven(Format::Xls))
            .then_some(Format::Xls);
    }
    let dir = directory(data)?;
    if dir.shift != 0 || dir.end != data.len() {
        return None;
    }
    match zip(data, None) {
        Content::Proven(format @ (Format::Xlsx | Format::Xlsm | Format::Ods)) => Some(format),
        _ => None,
    }
}

/// The streams at the top of a compound file (OLE2) name its application.
fn compound(data: &[u8]) -> Content {
    let Some((names, class)) = root_streams(data) else {
        return Content::Binary;
    };
    let has = |name: &str| names.iter().any(|n| n.eq_ignore_ascii_case(name));
    if has("EncryptedPackage") {
        return Content::Encrypted;
    }
    if has("WordDocument") {
        return Content::Proven(Format::Doc);
    }
    if has("Workbook") || has("Book") {
        return Content::Proven(Format::Xls);
    }
    // PowerPoint 95 can store a second copy for PowerPoint 97, in a storage of its own.
    if has("PowerPoint Document") || has("PP97_DUALSTORAGE") {
        return Content::Proven(Format::Ppt);
    }
    // Programs from before Office 97 and beside it.
    const OTHERS: [(&str, &str); 10] = [
        ("PP40", "a PowerPoint 4 presentation"),
        ("StarWriterDocument", "a StarWriter document"),
        ("StarCalcDocument", "a StarCalc spreadsheet"),
        ("StarDrawDocument", "a StarImpress or StarDraw document"),
        ("StarDrawDocument3", "a StarImpress or StarDraw document"),
        ("WksSSWorkBook", "a Works spreadsheet"),
        ("MatOST", "a Works document"),
        ("PerfectOffice_MAIN", "a WordPerfect Office document"),
        ("Quill", "a Publisher document"),
        ("VisioDocument", "a Visio drawing"),
    ];
    if let Some((_, kind)) = OTHERS.iter().find(|(name, _)| has(name)) {
        return Content::Foreign(kind);
    }
    // The text of Works 3 to 6 lies in a stream of a common name. Its class names the program.
    const WORKS: [[u8; 8]; 3] = [
        [0x02, 0x13, 0x02, 0, 0, 0, 0, 0],
        [0xc2, 0xdb, 0xcd, 0x28, 0xe2, 0x0a, 0xce, 0x11],
        [0xb2, 0x5a, 0xa4, 0x0e, 0x0a, 0x9e, 0xd1, 0x11],
    ];
    if WORKS.contains(&class) {
        return Content::Foreign("a Works document");
    }
    if names.iter().any(|n| n.starts_with("__substg1.0_")) || has("__properties_version1.0") {
        return Content::Foreign("an Outlook message (MSG)");
    }
    Content::Binary
}

/// Names of the root storage's children (MS-CFB 2.6) and the first half of its class, reading only
/// the header, the FAT sectors on the directory chain and the directory itself.
fn root_streams(data: &[u8]) -> Option<(Vec<String>, [u8; 8])> {
    if u16_at(data, 0x1c)? != 0xfffe {
        return None;
    }
    let shift = u16_at(data, 0x1e)?;
    if shift != 9 && shift != 12 {
        return None;
    }
    let size = 1usize << shift;
    let sector = |n: u32| -> Option<&[u8]> {
        let at = (n as usize).checked_add(1)?.checked_mul(size)?;
        data.get(at..at + size)
    };
    let per_fat = size / 4;
    // The location of FAT sector k: in the header for the first 109, then in DIFAT sectors.
    let fat_sector = |k: usize| -> Option<u32> {
        if k < 109 {
            return u32_at(data, 0x4c + 4 * k);
        }
        let mut k = k - 109;
        let mut next = u32_at(data, 0x44)?;
        for _ in 0..ENTRIES {
            let block = sector(next)?;
            if k < per_fat - 1 {
                return u32_at(block, 4 * k);
            }
            k -= per_fat - 1;
            next = u32_at(block, size - 4)?;
        }
        None
    };
    let next = |n: u32| -> Option<u32> {
        let fat = sector(fat_sector(n as usize / per_fat)?)?;
        u32_at(fat, 4 * (n as usize % per_fat))
    };
    let mut chain = vec![u32_at(data, 0x30)?];
    let per_sector = size / 128;
    let entry = |chain: &mut Vec<u32>, id: u32| -> Option<[u8; 128]> {
        let index = id as usize / per_sector;
        while chain.len() <= index {
            if chain.len() >= ENTRIES {
                return None;
            }
            let following = next(*chain.last()?)?;
            if following >= 0xffff_fffa {
                return None;
            }
            chain.push(following);
        }
        let block = sector(chain[index])?;
        let at = (id as usize % per_sector) * 128;
        block.get(at..at + 128)?.try_into().ok()
    };
    let root = entry(&mut chain, 0)?;
    if root[66] != 5 {
        return None;
    }
    let mut names = Vec::new();
    let mut todo = vec![u32_at(&root, 76)?];
    let mut seen = 0;
    while let Some(id) = todo.pop() {
        if id >= 0xffff_fffa {
            continue;
        }
        seen += 1;
        if seen > ENTRIES {
            break;
        }
        let item = entry(&mut chain, id)?;
        let length = (u16_at(&item, 64)? as usize).min(64);
        let units: Vec<u16> = item[..length]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&u| u != 0)
            .collect();
        names.push(String::from_utf16_lossy(&units));
        todo.push(u32_at(&item, 68)?);
        todo.push(u32_at(&item, 72)?);
    }
    Some((names, root[80..88].try_into().ok()?))
}

/// Whether `data` begins with a UTF-32LE (`FF FE 00 00`) or UTF-32BE (`00 00 FE FF`)
/// byte order mark whose leading 4-byte units are valid non-NUL Unicode scalars.
/// Checking the scalars distinguishes UTF-32LE from a UTF-16LE file starting with NUL.
pub(crate) fn utf32_bom(data: &[u8]) -> Option<(&'static str, bool)> {
    let (name, le) = if data.starts_with(&[0xff, 0xfe, 0x00, 0x00]) {
        ("utf-32le", true)
    } else if data.starts_with(&[0x00, 0x00, 0xfe, 0xff]) {
        ("utf-32be", false)
    } else {
        return None;
    };
    let rest = &data[4..];
    if rest.is_empty() {
        return (!le).then_some((name, le));
    }
    if rest.len() < 4 {
        return None;
    }
    let check = &rest[..rest.len().min(256) & !3];
    let valid = check.as_chunks::<4>().0.iter().all(|&c| {
        let code = if le {
            u32::from_le_bytes(c)
        } else {
            u32::from_be_bytes(c)
        };
        code != 0 && char::from_u32(code).is_some()
    });
    valid.then_some((name, le))
}

/// Decode UTF-32LE/BE bytes following the 4-byte BOM. Returns the UTF-8 string
/// and whether any invalid scalar or trailing truncated bytes occurred.
pub(crate) fn decode_utf32(data: &[u8], le: bool) -> (String, bool) {
    let body = data.get(4..).unwrap_or_default();
    let mut out = String::with_capacity(body.len() / 2);
    let (chunks, rem) = body.as_chunks::<4>();
    let mut errors = !rem.is_empty();
    for &chunk in chunks {
        let code = if le {
            u32::from_le_bytes(chunk)
        } else {
            u32::from_be_bytes(chunk)
        };
        match char::from_u32(code) {
            Some(ch) => out.push(ch),
            None => {
                out.push('\u{fffd}');
                errors = true;
            }
        }
    }
    (out, errors)
}

/// No NUL and hardly any control characters, in UTF-8, UTF-16, UTF-32 or one legacy encoding.
fn looks_like_text(sample: &[u8]) -> bool {
    if sample.starts_with(b"\xff\xfe")
        || sample.starts_with(b"\xfe\xff")
        || sample.starts_with(b"\x00\x00\xfe\xff")
    {
        return true;
    }
    let nul = sample.contains(&0);
    if nul && utf16_without_mark(sample).is_some() {
        return true;
    }
    if nul {
        return false;
    }
    // A printer went back to strike a letter twice or to underline it.
    let controls = sample
        .iter()
        .filter(|&&b| {
            b < 0x20 && !matches!(b, 0x08 | b'\t' | b'\n' | b'\r' | 0x0c | 0x1b) || b == 0x7f
        })
        .count();
    // One stray control character does not make a short text binary.
    if controls > 1 && controls * 200 > sample.len() {
        return false;
    }
    match std::str::from_utf8(sample) {
        Ok(_) => true,
        // A sample may end inside a character.
        Err(e) if e.error_len().is_none() => true,
        // Legacy encodings use the high bytes freely. A C1-heavy sample is binary, or Japanese in
        // Shift_JIS or Russian of DOS: these have no control character, and so many bytes of other
        // data have some.
        Err(_) => {
            let high = sample.iter().filter(|&&b| (0x80..0xa0).contains(&b));
            high.count() * 20 < sample.len() || controls == 0 && sample.len() >= 64
        }
    }
}

/// UTF-16 without a byte order mark: most ASCII characters leave one byte of a pair zero.
fn utf16_without_mark(sample: &[u8]) -> Option<&'static Encoding> {
    let pairs = sample.len() / 2;
    // Most texts have no zero at all.
    if pairs < 8 || memchr::memchr(0, sample).is_none() {
        return None;
    }
    let zero = |parity: usize| {
        sample
            .iter()
            .skip(parity)
            .step_by(2)
            .filter(|&&b| b == 0)
            .count()
    };
    let (even, odd) = (zero(0), zero(1));
    if odd * 10 >= pairs * 6 && even * 20 <= pairs {
        Some(UTF_16LE)
    } else if even * 10 >= pairs * 6 && odd * 20 <= pairs {
        Some(UTF_16BE)
    } else {
        // In non-Latin prose the only ASCII may be the line separators.
        // Two CRLF pairs in the same byte order are independent records.
        // Require valid scalar values, no binary controls and no opposing
        // CRLF. Never reinterpret an otherwise valid UTF-8 document.
        if !sample.len().is_multiple_of(2)
            || (even < 4 && odd < 4)
            || std::str::from_utf8(sample).is_ok()
        {
            return None;
        }
        let mut le = 0;
        let mut be = 0;
        let pairs = sample.as_chunks::<2>().0;
        for pair in pairs.windows(2) {
            match pair {
                [[13, 0], [10, 0]] => le += 1,
                [[0, 13], [0, 10]] => be += 1,
                _ => (),
            }
        }
        let encoding = match (le, be) {
            (2.., 0) => UTF_16LE,
            (0, 2..) => UTF_16BE,
            _ => return None,
        };
        let text = encoding.decode_without_bom_handling_and_without_replacement(sample)?;
        (!text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t' | '\u{c}')))
        .then_some(encoding)
    }
}

/// The encoding of text that has neither a byte order mark nor a declaration.
/// Prefer UTF-8 where the multibyte sequences give clear evidence for it.
pub fn guess_encoding(data: &[u8]) -> &'static Encoding {
    inferred(data).0
}

/// The second value counts bytes that require replacement in damaged UTF-8.
/// A valid input needs only its existing validation pass.
pub(super) fn inferred(data: &[u8]) -> (&'static Encoding, usize) {
    // ASCII in UTF-16 is valid UTF-8 too, so the pattern of zeros goes first.
    if let Some(utf16) = utf16_without_mark(&data[..data.len().min(SAMPLE)]) {
        return (utf16, 0);
    }
    if std::str::from_utf8(data).is_ok() {
        return (UTF_8, 0);
    }
    if let Some(count) = crate::text_damage::damaged_utf8(data) {
        return (UTF_8, count);
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
    let sample = &data[..data.len().min(1 << 20)];
    detector.feed(sample, sample.len() == data.len());
    (detector.guess(None, chardetng::Utf8Detection::Allow), 0)
}

/// The start of the text, decoded for telling formats apart.
fn sample_text(data: &[u8]) -> Cow<'_, str> {
    let sample = &data[..data.len().min(SAMPLE)];
    if let Some((_, le)) = utf32_bom(sample) {
        let aligned = &sample[..sample.len() & !3];
        return Cow::Owned(decode_utf32(aligned, le).0);
    }
    let encoding = Encoding::for_bom(sample)
        .map(|(e, _)| e)
        .unwrap_or_else(|| match std::str::from_utf8(sample) {
            // The sample may end inside a character; UTF-16 without a mark is
            // valid UTF-8 too, so its pattern of zeros is looked for first.
            Err(e) if e.error_len().is_none() && utf16_without_mark(sample).is_none() => UTF_8,
            _ => guess_encoding(sample),
        });
    let (text, _, _) = encoding.decode(sample);
    text
}

/// Which text format this is. `None` when the text
/// is not text after all (a legacy encoding guess full of control characters).
fn text_format(data: &[u8], named: Option<Format>, recover: bool) -> Option<Format> {
    let text = sample_text(data);
    // A guessed encoding can turn binary data into characters; real text has
    // hardly any control characters or replacement marks.
    let odd = text
        .chars()
        .filter(|&c| {
            c == '\u{fffd}'
                || (c.is_control()
                    && !matches!(c, '\t' | '\n' | '\r' | '\u{8}' | '\u{c}' | '\u{1b}'))
        })
        .count();
    if odd > 1 && odd * 100 > text.chars().count() {
        return None;
    }
    let cut = data.len() > SAMPLE;
    let head = text.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
    Some(if head.is_empty() {
        Format::Txt
    } else if let Some(format) = crate::powerbi::definition(head) {
        format
    } else if let Some(format) = crate::markup::workbooks::told(head, named) {
        format
    } else if dxf_text(head) {
        Format::Dxf
    } else if head.starts_with("{\\rtf") {
        Format::Rtf
    } else if let Some(markup) = markup(head, recover) {
        match markup {
            Format::Svg => Format::Xml,
            other => other,
        }
    } else if named == Some(Format::Svg) && head.starts_with('<') && !head.contains("<!ENTITY") {
        // The declaration or first tag itself may be cut. Never
        // reinterpret an internal DTD subset as a damaged drawing.
        Format::Xml
    } else if mail(head) {
        Format::Eml
    } else if let Some(json) = json(head, cut) {
        json
    } else if let Some(table) = delimited(head, cut, &['\t', ',', ';']) {
        // Before Markdown: a quoted cell may hold lines that look like a list.
        // Excel takes the quotes around a field away, and TSV keeps them.
        if table == Format::Tsv && named.is_some_and(workbook) && quoted(head) {
            Format::Csv
        } else {
            table
        }
    } else if named.is_some_and(|format| workbook(format) || document(format)) && page(head) {
        Format::Html
    } else if markdown(head) {
        Format::Md
    } else if let Some(table) = delimited(head, cut, &['|']) {
        // After Markdown, whose tables have pipes too.
        table
    } else {
        Format::Txt
    })
}

/// ASCII DXF: optional `999` comments, then group code 0 and `SECTION`.
fn dxf_text(head: &str) -> bool {
    // The caller already bounds the byte sample. A drawing may have
    // an arbitrary number of complete comment groups in that sample.
    let mut lines = head.lines().map(str::trim);
    while let Some(code) = lines.next() {
        match code {
            "999" => {
                lines.next();
            }
            "0" => return lines.next() == Some("SECTION"),
            _ => return false,
        }
    }
    false
}

/// HTML elements that begin pages and fragments (WHATWG HTML).
#[rustfmt::skip]
const HTML_TAGS: &[&str] = &[
    "html", "head", "body", "meta", "title", "link", "base", "style", "script", "noscript", "div",
    "p", "span", "pre", "code", "blockquote", "table", "caption", "thead", "tbody", "tr", "td",
    "th", "h1", "h2", "h3", "h4", "h5", "h6", "hgroup", "img", "a", "b", "i", "u", "em", "strong",
    "small", "font", "br", "hr", "center", "section", "article", "aside", "main", "header",
    "footer", "nav", "address", "ul", "ol", "li", "dl", "dt", "dd", "form", "input", "button",
    "select", "textarea", "label", "fieldset", "iframe", "picture", "figure", "figcaption",
    "video", "audio", "canvas", "details", "summary", "template",
];

/// HTML, SVG or other XML, from the first element after declarations and comments.
pub(super) fn markup(head: &str, recover: bool) -> Option<Format> {
    if !head.starts_with('<') {
        return None;
    }
    let mut rest = head;
    let mut declared = false;
    // Skip the XML declaration, processing instructions, comments and a DOCTYPE.
    for _ in 0..32 {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("<?") {
            declared |= after.starts_with("xml");
            rest = after.split_once("?>")?.1;
        } else if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.split_once("-->").map_or("", |(_, r)| r);
        } else if rest
            .get(..9)
            .is_some_and(|s| s.eq_ignore_ascii_case("<!doctype"))
        {
            let (doctype, after) = rest.split_once('>')?;
            if doctype[9..]
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("html")
            {
                return Some(Format::Html);
            }
            declared = true;
            rest = after;
        } else {
            break;
        }
    }
    let element = rest.strip_prefix('<')?;
    let name: String = element
        .chars()
        .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
        .collect();
    if name.is_empty() {
        return declared.then_some(Format::Xml);
    }
    let local = name
        .rsplit(':')
        .next()
        .unwrap_or(&name)
        .to_ascii_lowercase();
    if HTML_TAGS.contains(&local.as_str()) && (local == "html" || !declared) {
        return Some(Format::Html);
    }
    // A drawing may end inside its first tag. A bare <svg> followed
    // by ordinary prose is still a text fragment.
    let tail = &element[name.len()..];
    if recover
        && local == "svg"
        && (!tail.starts_with('>') || tail.contains('<') || tail.trim_end() == ">")
    {
        return Some(Format::Svg);
    }
    // A lone `<word>` at the start of prose is not yet markup.
    (declared || head.contains("</") || head.contains("/>")).then_some(Format::Xml)
}

/// Whether a text holds a table of a web page. The page then begins with words, such as a title or
/// the notices of the program that wrote it.
fn page(head: &str) -> bool {
    let small = head.to_ascii_lowercase();
    let table = small.split_once("<table").map_or("", |(_, rest)| rest);
    let row = table.split_once("<tr").map_or("", |(_, rest)| rest);
    row.contains("<td") || row.contains("<th")
}

/// RFC 5322 header fields from the first line. Every message has at least the
/// two that RFC 5322 requires (the date and the originator), and at least one
/// field must be one that only mail uses.
pub(super) fn mail(head: &str) -> bool {
    const KNOWN: [&str; 18] = [
        "from",
        "to",
        "cc",
        "subject",
        "date",
        "message-id",
        "mime-version",
        "received",
        "return-path",
        "delivered-to",
        "reply-to",
        "content-type",
        "x-mailer",
        "dkim-signature",
        "authentication-results",
        "in-reply-to",
        "references",
        "sender",
    ];
    const STRONG: [&str; 6] = [
        "from",
        "received",
        "return-path",
        "message-id",
        "delivered-to",
        "mime-version",
    ];
    // A message saved in an mbox file starts with the envelope line
    // "From sender date" (RFC 4155), then its header fields.
    let head = match head.strip_prefix("From ") {
        Some(rest) if !rest.starts_with([' ', ':']) => rest.split_once('\n').map_or("", |(_, r)| r),
        _ => head,
    };
    let (mut known, mut strong) = (0, false);
    for (i, line) in head.lines().take(200).enumerate() {
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) && i > 0 {
            continue;
        }
        let Some((field, _)) = line.split_once(':') else {
            return false;
        };
        if field.is_empty() || !field.bytes().all(|b| (33..127).contains(&b)) {
            return false;
        }
        let field = field.to_ascii_lowercase();
        if KNOWN.contains(&field.as_str()) {
            known += 1;
            strong |= STRONG.contains(&field.as_str());
        }
    }
    known >= 2 && strong
}

/// One JSON value, or JSON Lines: several values, each ending its line.
fn json(head: &str, cut: bool) -> Option<Format> {
    if !head.starts_with(['{', '[']) {
        return None;
    }
    let mut values = serde_json::Deserializer::from_str(head).into_iter::<serde::de::IgnoredAny>();
    let mut count = 0;
    loop {
        let before = values.byte_offset();
        match values.next() {
            Some(Ok(_)) => {
                // A second value must start on a new line.
                if count > 0
                    && !head[before..]
                        .trim_start_matches([' ', '\t'])
                        .starts_with(['\r', '\n'])
                {
                    return None;
                }
                count += 1;
            }
            // A sample can stop in the middle of a value.
            Some(Err(e)) if e.is_eof() && cut => break,
            Some(Err(_)) => return None,
            None => break,
        }
        if count >= 20 {
            break;
        }
    }
    match count {
        0 if cut => Some(Format::Json),
        0 => None,
        1 => Some(Format::Json),
        _ => Some(Format::Jsonl),
    }
}

/// Markdown when the text shows one mark that only Markdown writes (an ATX or
/// setext heading, a fence, a table delimiter row) or two kinds of mark that
/// plain text uses too (a list of two items, a quote, a link, strong emphasis).
/// The weights of the score say exactly that.
fn markdown(head: &str) -> bool {
    let (mut headings, mut fences, mut rules, mut items, mut quotes, mut links, mut strong) =
        (0, 0, 0, 0, 0, 0, 0);
    let mut previous = "";
    for line in head.lines().take(400) {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if indent <= 3 {
            let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
            if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with([' ', '\t']) {
                headings += 1;
            }
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fences += 1;
            }
            if trimmed.starts_with("> ") {
                quotes += 1;
            }
            if (trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ "))
                || trimmed.split_once(['.', ')']).is_some_and(|(n, rest)| {
                    !n.is_empty()
                        && n.len() <= 3
                        && n.bytes().all(|b| b.is_ascii_digit())
                        && rest.starts_with(' ')
                })
            {
                items += 1;
            }
            let rule = trimmed.trim_end();
            if rule.len() >= 3
                && rule.contains('-')
                && rule.contains('|')
                && rule.bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' '))
            {
                rules += 1;
            }
            if !previous.trim().is_empty()
                && rule.len() >= 3
                && (rule.bytes().all(|b| b == b'=') || rule.bytes().all(|b| b == b'-'))
            {
                headings += 1;
            }
        }
        if line.contains("](") && line.contains('[') {
            links += 1;
        }
        if line.matches("**").count() >= 2 {
            strong += 1;
        }
        previous = line;
    }
    let score = 2 * usize::from(headings > 0)
        + 2 * usize::from(fences > 0)
        + 2 * usize::from(rules > 0)
        + usize::from(items >= 2)
        + usize::from(quotes > 0)
        + usize::from(links > 0)
        + usize::from(strong > 0);
    score >= 2
}

/// CSV or TSV: records that split into the same number of fields, at least
/// two. Quoted fields may hold delimiters, quotes and line breaks. A title
/// above the header or a few ragged rows do not decide; most records must
/// agree, and most of those must fill two fields or more.
fn delimited(head: &str, cut: bool, delimiters: &[char]) -> Option<Format> {
    for &delimiter in delimiters {
        let found = records(head, delimiter, cut);
        let mut counts = std::collections::BTreeMap::new();
        for &(width, _) in &found {
            *counts.entry(width).or_insert(0_usize) += 1;
        }
        let Some((&width, &agreeing)) = counts.iter().max_by_key(|&(&w, &n)| (n, w)) else {
            continue;
        };
        if width < 2 || agreeing < 2 || agreeing * 5 < found.len() * 4 {
            continue;
        }
        // Lines that end with a delimiter or start with one, such as verse
        // ending in commas or indented code, fill only one field.
        let filled = found
            .iter()
            .filter(|&&(w, filled)| w == width && filled >= 2)
            .count();
        if filled * 2 < agreeing {
            continue;
        }
        // Two short lines with one comma each are as likely prose.
        if delimiter != '\t' && width == 2 && agreeing < 3 {
            continue;
        }
        return Some(if delimiter == '\t' {
            Format::Tsv
        } else {
            Format::Csv
        });
    }
    None
}

/// Whether a text in fields, with tabs between them, has quotes around one of them.
fn quoted(head: &str) -> bool {
    head.lines().flat_map(|line| line.split('\t')).any(|field| {
        let inner = field
            .strip_prefix('"')
            .and_then(|field| field.strip_suffix('"'));
        inner.is_some_and(|inner| !inner.is_empty())
    })
}

/// The width and the number of non-empty fields of every record of a delimited
/// text in the sample, which bounds the work: a table may sit below a title and
/// a block of notes, so no smaller count of records decides. A quote opens a
/// field only at its start, and a doubled quote inside it is a quote. Empty
/// lines are skipped, and so is a last record that the sample may have cut.
fn records(head: &str, delimiter: char, cut: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut width, mut filled, mut content) = (1, 0, false);
    let (mut quoted, mut start, mut line) = (false, true, false);
    let mut chars = head.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    content = true;
                } else {
                    quoted = false;
                }
            } else if !c.is_whitespace() {
                content = true;
            }
            continue;
        }
        match c {
            '"' if start => {
                quoted = true;
                start = false;
                line = true;
            }
            '\n' => {
                if line {
                    out.push((width, filled + usize::from(content)));
                }
                (width, filled, content) = (1, 0, false);
                (start, line) = (true, false);
            }
            '\r' => {}
            c if c == delimiter => {
                filled += usize::from(content);
                width += 1;
                content = false;
                (start, line) = (true, true);
            }
            c if !c.is_whitespace() => {
                content = true;
                start = false;
                line = true;
            }
            _ => {}
        }
    }
    if line && !cut && !quoted {
        out.push((width, filled + usize::from(content)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(name: &str, data: &[u8]) -> Format {
        route(Path::new(name), data).unwrap().format
    }

    #[test]
    fn text_without_a_name() {
        assert_eq!(
            format("", b"# Title\n\nSome *text* and a [link](x).\n"),
            Format::Md
        );
        assert_eq!(format("", b"a,b,c\n1,2,3\n4,5,6\n"), Format::Csv);
        assert_eq!(format("", b"a\tb\n1\t2\n"), Format::Tsv);
        assert_eq!(format("", b"{\"a\": 1}\n{\"a\": 2}\n"), Format::Jsonl);
        assert_eq!(format("", b"{\"a\": [1, 2]}"), Format::Json);
        assert_eq!(format("", b"<!DOCTYPE html><p>x</p>"), Format::Html);
        assert_eq!(
            format("", b"<?xml version=\"1.0\"?><r><a/></r>"),
            Format::Xml
        );
        assert_eq!(format("", b"Just a sentence, with a comma.\n"), Format::Txt);
        assert_eq!(
            format("", b"<html><p>One \x01 stray control</p></html>"),
            Format::Html
        );
        assert!(route(Path::new(""), b"\x01\x02 two controls in a short text").is_err());
        assert_eq!(format("", b""), Format::Txt);
        assert_eq!(
            format(
                "",
                b"From: a@example.com\nTo: b@example.com\nSubject: Hi\n\nBody\n"
            ),
            Format::Eml
        );
        assert_eq!(
            format("", b"  0\nSECTION\n  2\nHEADER\n  0\nENDSEC\n  0\nEOF\n"),
            Format::Dxf
        );
    }

    #[test]
    fn a_name_that_says_text_keeps_text() {
        assert_eq!(format("x.txt", b"{\"a\": 1}"), Format::Txt);
        assert_eq!(format("x.csv", b"# not a heading\n"), Format::Csv);
        let route = route(
            Path::new("report.pdf"),
            b"# Report\n\nText with **bold**.\n",
        )
        .unwrap();
        assert_eq!(route.format, Format::Md);
        assert_eq!(
            route.notice.as_deref(),
            Some("report.pdf is Markdown, not PDF: read as Markdown.")
        );
    }

    #[test]
    fn signatures_win_over_names() {
        assert_eq!(format("x.txt", b"%PDF-1.7\n"), Format::Pdf);
        assert_eq!(format("x.docx", b"{\\rtf1 hello}"), Format::Rtf);
        assert_eq!(format("x.png", b"\xff\xd8\xff\xe0rest"), Format::Jpeg);
        assert_eq!(format("x.xlsm", b"\x89PNG\r\n\x1a\nrest"), Format::Png);
        // Families keep the name's choice.
        assert_eq!(format("x.jpg", b"\xff\xd8\xff\xe0"), Format::Jpeg);
        assert!(
            route(Path::new("x.jpg"), b"\xff\xd8\xff")
                .unwrap()
                .notice
                .is_none()
        );
    }

    #[test]
    fn binary_without_a_signature_keeps_its_name_or_fails() {
        let noise: Vec<u8> = (0..4096u32).map(|i| (i * 7919 % 251) as u8).collect();
        assert_eq!(format("x.pdf", &noise), Format::Pdf);
        let error = route(Path::new("blob"), &noise).unwrap_err().to_string();
        assert!(
            error.starts_with("unsupported format: blob is not"),
            "{error}"
        );
        assert_eq!(
            route(Path::new("x.bin"), &noise).unwrap_err().to_string(),
            "unsupported format: bin"
        );
    }

    #[test]
    fn archives_are_named() {
        let error = route(Path::new("a.tgz"), b"\x1f\x8b\x08\0rest").unwrap_err();
        assert!(error.to_string().contains("gzip archive"), "{error}");
        assert_eq!(archive(b"\x1f\x8b\x08\0rest"), Some("gzip"));
        assert_eq!(archive(b"%PDF-1.4"), None);
    }

    #[test]
    fn json_stops_at_a_syntax_error() {
        assert_eq!(json("{\"a\": 1} trailing", false), None);
        assert_eq!(json("[1, 2,", true), Some(Format::Json));
        assert_eq!(json("[1, 2,", false), None);
        assert_eq!(json("{} {}", false), None);
    }

    #[test]
    fn legacy_encodings_and_utf16() {
        assert_eq!(guess_encoding("plain".as_bytes()), UTF_8);
        let text = "Grüße aus Köln, schöne Straße. Größere Übungen für Bären.".repeat(4);
        let (latin, _, _) = encoding_rs::WINDOWS_1252.encode(&text);
        assert_eq!(guess_encoding(&latin), encoding_rs::WINDOWS_1252);
        let utf16: Vec<u8> = "plain text here"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        assert_eq!(guess_encoding(&utf16), UTF_16LE);
        assert_eq!(format("", &utf16), Format::Txt);
    }

    #[test]
    fn tables_without_a_name() {
        // Quoted cells with delimiters, doubled quotes and line breaks.
        let quoted = b"id,name,notes\n1,\"Smith, J\",\"line one\nline two\"\n2,Lee,\"say \"\"hi\"\"\"\n3,Ng,ok\n";
        assert_eq!(format("", quoted), Format::Csv);
        // A title above the header and a short last row.
        let mut titled =
            String::from("Readings provided on 28 Aug 2026 by the unit\n\nstation,date,level\n");
        for i in 1..=12 {
            titled.push_str(&format!("S{i},2026-08-{i:02},{i}.5\n"));
        }
        titled.push_str("S13,2026-08-13\n");
        assert_eq!(format("", titled.as_bytes()), Format::Csv);
        // An inch mark inside an unquoted cell is not a quote.
        let inches = b"pipe,size,count\nsteel,6\" long,4\ncopper,2\" short,7\niron,1\",2\n";
        assert_eq!(format("", inches), Format::Csv);
        // A cell holding list lines and bold text is a table, not Markdown.
        let listed = b"\"**Instructions**\n- choose a row\n- copy its id\",x,y\n,1,2\n,3,4\n,5,6\n";
        assert_eq!(format("", listed), Format::Csv);
        assert_eq!(format("", b"a\tb\tc\n1\t2\t3\n4\t5\t6\n"), Format::Tsv);
        assert_eq!(format("", b"a;b;c\n1;2;3\n4;5;6\n"), Format::Csv);
        // Near misses: verse ending in commas, indented code, prose with commas.
        let verse = b"Roses are red,\nviolets are blue,\nsugar is sweet,\nand so are you,\n";
        assert_eq!(format("", verse), Format::Txt);
        let code = b"\tlet a = 1;\n\tlet b = 2;\n\tlet c = a + b;\n\tprint(c);\n";
        assert_eq!(format("", code), Format::Txt);
        let prose = b"The cat sat, then slept.\nIt woke at noon, ate, and left.\nNobody saw it.\nThe end, they say.\n";
        assert_eq!(format("", prose), Format::Txt);
        // A Markdown table stays Markdown.
        assert_eq!(
            format("", b"| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n"),
            Format::Md
        );
        // Malformed: a quote that never closes holds the rest of the text.
        assert_eq!(format("", b"\"a,b\nc,d\ne,f\n"), Format::Txt);
        assert!(records("\"", ',', false).is_empty());
        // Every record of the sample counts: a table below a title and a block
        // of notes is a table, and the same notes above prose are not.
        assert_eq!(records(&"a,b\n".repeat(1000), ',', false).len(), 1000);
        let mut notes = String::from("Station report\nPredicted levels\nAll times local\n");
        for i in 1..=32 {
            notes.push_str(&format!("Note {i},value {i}\n"));
        }
        let mut table = notes.clone() + "date,time,level,kind\n";
        for i in 0..300 {
            table.push_str(&format!(
                "2026-01-{:02},{:02}:15,{}.2,high\n",
                i % 28 + 1,
                i % 24,
                i % 3
            ));
        }
        assert_eq!(format("", table.as_bytes()), Format::Csv);
        let mut prose = notes;
        for i in 0..300 {
            prose.push_str(&format!(
                "Day {i} was calm, and the water stayed low{}.\n",
                ", then rose".repeat(i % 3)
            ));
        }
        assert_eq!(format("", prose.as_bytes()), Format::Txt);
    }

    #[test]
    fn mbox_messages_and_html_fragments() {
        let mbox = b"From someone@example.org Wed Jul 20 17:35:09 2016\nReceived: from mail.example.org\nFrom: A <a@example.org>\nTo: b@example.org\nSubject: Hello\nMessage-ID: <1@example.org>\n\nBody\n";
        assert_eq!(format("", mbox), Format::Eml);
        assert_eq!(
            format("", b"From here on, the road runs north.\nIt is quiet.\n"),
            Format::Txt
        );
        // A fragment that starts with an HTML element, with an entity XML lacks.
        let pre = b"<pre>Internet Engineering Task Force&nbsp;(IETF)\nText\n</pre>\n";
        assert_eq!(format("", pre), Format::Html);
        assert_eq!(format("", b"<record><name>x</name></record>"), Format::Xml);
        // A declared XML document keeps an HTML-like root.
        assert_eq!(
            format("", b"<?xml version=\"1.0\"?><table><row/></table>"),
            Format::Xml
        );
    }

    #[test]
    fn a_page_that_begins_with_words_is_told_by_its_table() {
        let page = b"Data by year\n\n<TABLE border=1><tr><td>a, b</td></tr></TABLE>";
        for name in ["a.xls", "a.xlsx", "a.doc"] {
            assert_eq!(format(name, page), Format::Html, "{name}");
        }
        for name in ["", "a.txt", "a.md"] {
            assert_ne!(format(name, page), Format::Html, "{name}");
        }
        assert_eq!(format("a.xls", b"a <table> of <tr> words"), Format::Txt);
        // Fields that hold pages stay fields.
        let fields = b"id,text\n1,<table><tr><td>a</td></tr></table>\n2,<p>b</p>\n";
        assert_eq!(format("a.xls", fields), Format::Csv);
    }

    #[test]
    fn a_sample_cut_inside_a_character_is_still_utf8() {
        // Mostly Chinese, so that a legacy guess would garble it into a binary.
        let item = "  {\r\n    \"名稱\": \"臺北市立圖書館總館\",\r\n    \"地址\": \"臺北市大安區建國南路二段\"\r\n  },\r\n";
        let data = (0..item.len())
            .find_map(|pad| {
                let mut data = format!("[{}\r\n", " ".repeat(pad)).into_bytes();
                while data.len() < SAMPLE + 64 {
                    data.extend_from_slice(item.as_bytes());
                }
                data.extend_from_slice(b"  {}\r\n]\r\n");
                std::str::from_utf8(&data[..SAMPLE])
                    .is_err_and(|e| e.error_len().is_none())
                    .then_some(data)
            })
            .expect("one padding cuts a character");
        assert!(sample_text(&data).starts_with('['));
        assert!(sample_text(&data).contains("臺北市大安區建國南路二段"));
        assert_eq!(format("", &data), Format::Json);
    }
}

#[cfg(test)]
#[path = "route_tests.rs"]
mod every_format;
