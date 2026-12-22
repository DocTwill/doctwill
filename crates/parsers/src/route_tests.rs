//! Every format under its own name, without a name and under three wrong
//! names. Each sample is built here, just enough of the format to route.
use super::*;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

fn package(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in parts {
        // ODF wants its `mimetype` first and stored; the others do not care.
        zip.start_file(*name, stored).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn compound(streams: &[&str]) -> Vec<u8> {
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for name in streams {
        file.create_stream(format!("/{name}"))
            .unwrap()
            .write_all(b"data")
            .unwrap();
    }
    // An embedded object deeper down must not decide the type.
    file.create_storage("/ObjectPool").unwrap();
    file.create_stream("/ObjectPool/Workbook").unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn media(brands: &[u8]) -> Vec<u8> {
    let mut data = ((16 + brands.len()) as u32).to_be_bytes().to_vec();
    data.extend_from_slice(b"ftyp");
    data.extend_from_slice(&brands[..4]);
    data.extend_from_slice(&[0, 0, 0, 0]);
    data.extend_from_slice(brands);
    data.extend_from_slice(&[0; 32]);
    data
}

fn bitmap() -> Vec<u8> {
    let mut data = b"BM".to_vec();
    data.extend_from_slice(&58u32.to_le_bytes());
    data.extend_from_slice(&[0; 4]);
    data.extend_from_slice(&54u32.to_le_bytes());
    data.extend_from_slice(&40u32.to_le_bytes());
    data.extend_from_slice(&[0; 36]);
    data
}

fn samples() -> Vec<(Format, &'static str, Vec<u8>)> {
    use Format::*;
    let ooxml = |part: &str| package(&[("[Content_Types].xml", b"<Types/>"), (part, b"<x/>")]);
    let odf = |kind: &str| {
        let mime = format!("application/vnd.oasis.opendocument.{kind}");
        package(&[
            ("mimetype", mime.as_bytes()),
            ("content.xml", b"<office:document-content/>"),
        ])
    };
    vec![
        (Txt, "txt", b"Chapter one\nIt was a quiet morning in the valley.\n".to_vec()),
        (
            Md,
            "md",
            b"# Title\n\n- one\n- two\n\nSee [the docs](https://example.com).\n".to_vec(),
        ),
        (Csv, "csv", b"name,city,age\nAda,London,36\nLinus,Helsinki,54\n".to_vec()),
        (Tsv, "tsv", b"name\tcity\nAda\tLondon\nLinus\tHelsinki\n".to_vec()),
        (Json, "json", b"{\"name\": \"Ada\", \"tags\": [1, 2]}\n".to_vec()),
        (Jsonl, "jsonl", b"{\"a\": 1}\n{\"a\": 2}\n{\"a\": 3}\n".to_vec()),
        (Pdf, "pdf", b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj\n<<>>\nendobj\n%%EOF\n".to_vec()),
        (Docx, "docx", ooxml("word/document.xml")),
        (Pptx, "pptx", ooxml("ppt/presentation.xml")),
        (Xlsx, "xlsx", ooxml("xl/workbook.xml")),
        (
            Xlsm,
            "xlsm",
            package(&[("xl/workbook.xml", b"<w/>"), ("xl/vbaProject.bin", b"vba")]),
        ),
        (Doc, "doc", compound(&["WordDocument", "1Table"])),
        (Ppt, "ppt", compound(&["PowerPoint Document", "Current User"])),
        (Pps, "pps", compound(&["PowerPoint Document"])),
        (Xls, "xls", compound(&["Workbook"])),
        (Dxf, "dxf", b"  0\nSECTION\n  2\nHEADER\n  0\nENDSEC\n  0\nEOF\n".to_vec()),
        (Dwg, "dwg", [&b"AC1032\0\0\0\0\0\0"[..], &[7; 64]].concat()),
        (
            Html,
            "html",
            b"<!DOCTYPE html><html><body><h1>Hi</h1></body></html>".to_vec(),
        ),
        (
            Xml,
            "xml",
            b"<?xml version=\"1.0\"?>\n<catalog><book id=\"1\">Rust</book></catalog>\n".to_vec(),
        ),
        (Odt, "odt", odf("text")),
        (Odp, "odp", odf("presentation")),
        (Ods, "ods", odf("spreadsheet")),
        (Rtf, "rtf", b"{\\rtf1\\ansi Hello}".to_vec()),
        (
            Eml,
            "eml",
            b"From: Ada <ada@example.com>\nTo: Linus <l@example.com>\nSubject: Plans\nDate: Mon, 1 Jan 2024 10:00:00 +0000\n\nHello.\n"
                .to_vec(),
        ),
        (Png, "png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec()),
        (Jpeg, "jpg", b"\xff\xd8\xff\xe0\0\x10JFIF\0".to_vec()),
        (Bmp, "bmp", bitmap()),
        (Webp, "webp", b"RIFF\x24\0\0\0WEBPVP8 ".to_vec()),
        (Tiff, "tif", b"II*\0\x08\0\0\0\0\0".to_vec()),
        (Gif, "gif", b"GIF89a\x01\0\x01\0\0\0\0;".to_vec()),
        (Heic, "heic", media(b"heicmif1heic")),
        (Avif, "avif", media(b"avifmif1miaf")),
    ]
}

#[test]
fn every_format_routes_by_content() {
    let samples = samples();
    assert_eq!(samples.len(), 32);
    for (format, ext, data) in &samples {
        let own = route(Path::new(&format!("sample.{ext}")), data).unwrap();
        assert_eq!(
            (own.format, own.notice),
            (*format, None),
            "{ext} under its own name"
        );
        // Without a name, one reader can still not tell a show from a deck.
        let unnamed = route(Path::new(""), data).unwrap();
        assert_eq!(
            family(unnamed.format),
            family(*format),
            "{ext} without a name"
        );
        assert!(unnamed.notice.is_none());
        // Text keeps a name that says text, so text is tried under binary names.
        let wrong: Vec<&str> = ["pdf", "docx", "png", "xls", "txt"]
            .into_iter()
            .filter(|w| {
                Format::detect(Path::new(&format!("x.{w}")))
                    .ok()
                    .map(family)
                    != Some(family(*format))
            })
            .filter(|w| !(textual(*format) && *w == "txt"))
            .take(3)
            .collect();
        assert_eq!(wrong.len(), 3);
        for other in wrong {
            let routed = route(Path::new(&format!("sample.{other}")), data).unwrap();
            assert_eq!(
                family(routed.format),
                family(*format),
                "{ext} named .{other}"
            );
            let notice = routed.notice.unwrap_or_default();
            assert!(
                notice.starts_with(&format!("sample.{other} is ")),
                "{notice}"
            );
        }
    }
}

#[test]
fn polyglots_take_the_signature_at_the_start() {
    let pdf = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\n%%EOF\n";
    let docx = package(&[("word/document.xml", b"<w:document/>")]);
    let both = [&pdf[..], &docx].concat();
    assert_eq!(
        route(Path::new("x.docx"), &both).unwrap().format,
        Format::Pdf
    );
    // A ZIP that stores a PDF has `%PDF-` near its start, and is still an archive.
    let stored = package(&[("a.pdf", pdf)]);
    let error = route(Path::new("bundle"), &stored).unwrap_err().to_string();
    assert!(error.contains("ZIP archive"), "{error}");
    // The directory of a ZIP behind other data is still found.
    let shifted = [&b"prefix data "[..], &docx].concat();
    assert_eq!(zip(&shifted, None), Content::Proven(Format::Docx));
}

#[test]
fn foreign_and_protected_files_say_what_they_are() {
    let encrypted = compound(&["EncryptionInfo", "EncryptedPackage"]);
    let error = route(Path::new("budget.xlsx"), &encrypted)
        .unwrap_err()
        .to_string();
    assert!(error.contains("protected by a password"), "{error}");
    let epub = package(&[
        ("mimetype", b"application/epub+zip"),
        ("content.opf", b"<p/>"),
    ]);
    let error = route(Path::new("book.epub"), &epub)
        .unwrap_err()
        .to_string();
    assert!(error.contains("an EPUB book"), "{error}");
    let message = compound(&["__substg1.0_0037001F", "__properties_version1.0"]);
    assert!(
        route(Path::new("x.msg"), &message)
            .unwrap_err()
            .to_string()
            .contains("Outlook")
    );
    let video = media(b"isomiso2mp41");
    assert!(
        route(Path::new("clip.mp4"), &video)
            .unwrap_err()
            .to_string()
            .contains("video")
    );
}

#[test]
fn zip64_locator_must_point_to_a_record_before_the_locator() {
    let mut data = package(&[("word/document.xml", b"<w/>")]);
    let end = data.len() - 22;
    let mut footer = data.split_off(end);
    let mut record = [0; 56];
    record[..4].copy_from_slice(b"PK\x06\x06");
    record[4..12].copy_from_slice(&44u64.to_le_bytes());
    record[32] = 1;
    record[40..44].copy_from_slice(&footer[12..16]);
    record[48..52].copy_from_slice(&footer[16..20]);
    data.extend(record);
    data.extend(b"PK\x06\x07");
    data.extend([0; 4]);
    let at = data.len();
    data.extend((end as u64).to_le_bytes());
    data.extend(1u32.to_le_bytes());
    footer[10..20].fill(0xff);
    data.extend(footer);
    assert_eq!(zip(&data, None), Content::Proven(Format::Docx));
    for offset in [usize::MAX, usize::MAX - 2, end + 1, at] {
        data[at..at + 8].copy_from_slice(&(offset as u64).to_le_bytes());
        assert!(directory(&data).is_none());
        assert_eq!(zip(&data, None), Content::Binary);
    }
}

#[test]
fn a_fragment_of_the_named_binary_signature_is_not_a_word() {
    for (format, ext, data) in samples() {
        if textual(format) {
            continue;
        }
        let path = format!("sample.{ext}");
        let path = Path::new(&path);
        let routed = route(path, &data[..1]).unwrap();
        assert_eq!(routed.format, format, "{ext}");
        assert!(routed.notice.is_none());
    }
    for (ext, fragment, expected) in [
        ("docx", &b"PK"[..], Format::Docx),
        ("pdf", b"%PD", Format::Pdf),
        ("dwg", b"AC10", Format::Dwg),
        ("gif", b"GIF8", Format::Gif),
        ("tiff", b"MM", Format::Tiff),
        ("webp", b"RIFF", Format::Webp),
    ] {
        let path = format!("a.{ext}");
        assert_eq!(route(Path::new(&path), fragment).unwrap().format, expected);
    }
    for (name, data) in [
        ("a.txt", &b"P"[..]),
        ("a.xlsx", b"Q"),
        ("a.doc", b"PK"),
        ("a.docx", b"PK orders"),
        ("a.gif", b"Gifts"),
        ("a.pdf", b"%Growth"),
        ("", b"G"),
    ] {
        assert_eq!(route(Path::new(name), data).unwrap().format, Format::Txt);
    }
}

#[test]
fn directories_are_bounded() {
    // A central directory that declares more entries than it holds ends at its data.
    let mut docx = package(&[("a.txt", b"a"), ("word/document.xml", b"<w/>")]);
    let end = docx.len() - 22;
    docx[end + 10..end + 12].copy_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(zip(&docx, None), Content::Proven(Format::Docx));
    // A compound file whose directory points at itself ends.
    let mut doc = compound(&["WordDocument"]);
    let size = 1usize << u16::from_le_bytes([doc[0x1e], doc[0x1f]]);
    let directory = (u32::from_le_bytes(doc[0x30..0x34].try_into().unwrap()) as usize + 1) * size;
    doc[directory + 68..directory + 72].copy_from_slice(&0u32.to_le_bytes());
    doc[directory + 76..directory + 80].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(compound_kind(&doc), Content::Binary);
}

fn compound_kind(data: &[u8]) -> Content {
    super::compound(data)
}

/// Undeclared text in the legacy encodings of several scripts decodes to its own
/// words. Valid UTF-8 and ASCII in UTF-16 without a mark keep their encodings.
#[test]
fn legacy_text_decodes_in_the_encoding_it_was_written_in() {
    use encoding_rs::*;
    let cases: [(&Encoding, &str); 14] = [
        (
            WINDOWS_1252,
            "Le café crème coûte trois euros à Genève, où l'été est doux et les élèves répètent.",
        ),
        (
            WINDOWS_1252,
            "Die Größe der Brücke überrascht; Prüfungen für Fußgänger und Bäcker folgen später.",
        ),
        (
            WINDOWS_1250,
            "Zażółć gęślą jaźń. Przyjechał późno, ale włączył światło i usiadł przy łóżku.",
        ),
        (
            WINDOWS_1251,
            "Привет, как дела? Это проверка кодировки текста, написанного по-русски вчера вечером.",
        ),
        (
            KOI8_R,
            "Съешь же ещё этих мягких французских булок, да выпей чаю. Это проверка кодировки.",
        ),
        (
            WINDOWS_1253,
            "Η γρήγορη καφέ αλεπού πηδάει πάνω από το τεμπέλικο σκυλί κάθε πρωί στην Αθήνα.",
        ),
        (
            WINDOWS_1255,
            "זהו טקסט בעברית שנכתב כדי לבדוק את זיהוי הקידוד של קבצים ישנים בלי הצהרה.",
        ),
        (
            WINDOWS_1256,
            "هذا نص باللغة العربية مكتوب لاختبار التعرف على ترميز الملفات القديمة بدون إعلان.",
        ),
        (
            WINDOWS_874,
            "นี่คือข้อความภาษาไทยที่เขียนขึ้นเพื่อทดสอบการตรวจจับการเข้ารหัสของไฟล์เก่า",
        ),
        (
            SHIFT_JIS,
            "これは日本語のテキストです。古いファイルの文字コードを宣言なしで判定できるか確認します。",
        ),
        (
            EUC_JP,
            "これは日本語のテキストです。古いファイルの文字コードを宣言なしで判定できるか確認します。",
        ),
        (
            GBK,
            "这是一段中文文本，用来检查没有声明的旧文件能否正确判断字符编码，以及标点符号。",
        ),
        (
            BIG5,
            "這是一段繁體中文文字，用來檢查沒有聲明的舊檔案能否正確判斷字元編碼與標點符號。",
        ),
        (
            EUC_KR,
            "이것은 한국어 텍스트입니다. 선언이 없는 오래된 파일의 인코딩을 올바르게 판단하는지 확인합니다.",
        ),
    ];
    for (written, text) in cases {
        let (bytes, _, lossy) = written.encode(text);
        assert!(!lossy, "{}", written.name());
        let guessed = guess_encoding(&bytes);
        let (read, _, _) = guessed.decode(&bytes);
        assert_eq!(
            read,
            text,
            "written in {}, guessed {}",
            written.name(),
            guessed.name()
        );
    }
    // Where there is nothing to guess, the rule does nothing.
    assert_eq!(guess_encoding("Grüße, 你好, привет".as_bytes()), UTF_8);
    assert_eq!(guess_encoding(b"plain ASCII words"), UTF_8);
    let wide: Vec<u8> = "Plain words in UTF-16"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(guess_encoding(&wide), UTF_16LE);
    let wide: Vec<u8> = "Plain words in UTF-16"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    assert_eq!(guess_encoding(&wide), UTF_16BE);
}

/// A message has at least the two fields that RFC 5322 requires, and one of its
/// fields is one that only mail uses. Memos and forms with a subject line are text.
#[test]
fn mail_has_two_header_fields_and_one_that_only_mail_uses() {
    let format = |data: &[u8]| route(Path::new(""), data).unwrap().format;
    // The two fields every message must have.
    let minimal = b"From: Ana <ana@example.es>\nDate: Tue, 2 Jan 2024 08:00:00 +0100\n\nHola.\n";
    assert_eq!(format(minimal), Format::Eml);
    // A saved draft: an originator and a subject, in any language.
    let draft = "From: 山田 <yamada@example.jp>\nSubject: 会議の件\n\nよろしくお願いします。\n";
    assert_eq!(format(draft.as_bytes()), Format::Eml);
    // One field alone, or only fields that memos and forms use too: the rule does nothing.
    assert_eq!(
        format(b"From: the desk of the editor\n\nNotes for Monday.\n"),
        Format::Txt
    );
    assert_eq!(
        format(b"To: all staff\nSubject: Fire drill\n\nThe drill is at noon.\n"),
        Format::Txt
    );
    assert_eq!(
        format("Date: 2024-01-02\nTitel: Bericht\n\nDer Bericht folgt.\n".as_bytes()),
        Format::Txt
    );
}

/// Text that only looks like a format stays text: each rule that reads text
/// must do nothing here.
#[test]
fn look_alikes_stay_text() {
    let format = |data: &[u8]| route(Path::new(""), data).unwrap().format;
    // ISO 32000 readers look for the header in the first 1,024 bytes only.
    let mut late = "A note about files.\n".repeat(60).into_bytes();
    late.extend_from_slice(b"%PDF-1.7 starts every PDF.\n");
    assert_eq!(format(&late), Format::Txt);
    assert_eq!(format(b"Some bytes first\n%PDF-1.7\n%%EOF\n"), Format::Pdf);
    // DXF needs group code 0 and SECTION, each on a line of its own.
    assert_eq!(format(b"0\nSECTIONS of the report follow.\n"), Format::Txt);
    // A heart, or one word in angle brackets at the start of prose, is not markup.
    assert_eq!(
        format(b"<3 to all of you, and see you soon.\n"),
        Format::Txt
    );
    assert_eq!(
        format(b"<note> buy milk and eggs\nand bread\n"),
        Format::Txt
    );
    // Braces and brackets around prose are not JSON.
    assert_eq!(format(b"{ this is not JSON }\n"), Format::Txt);
    assert_eq!(format(b"[draft] Minutes of the meeting\n"), Format::Txt);
}

#[test]
fn office_part_names_decide_routing_before_archive_expansion() {
    for (name, format) in [
        ("XL\\WorkBook.xml", Format::Xlsx),
        ("wOrD/Document.XML", Format::Docx),
        ("PPT\\Presentation.xml", Format::Pptx),
    ] {
        let data = package(&[(name, b"<x/>")]);
        assert_eq!(archive(&data), None);
        assert_eq!(route(Path::new("page.csv"), &data).unwrap().format, format);
    }
    // Only ASCII case and the separator are equivalent.
    let data = package(&[("Word/Docüment.xml", b"<x/>")]);
    assert_eq!(archive(&data), Some("ZIP"));
}

/// Files from before the compound file, under old and new Office names and without one. They have the
/// first record of Excel or the header of Word, and are told by it.
#[test]
fn old_office_files_without_a_container_are_told_by_their_content() {
    let sheet = |first: &[u8]| {
        let label = b"\x04\x02\x0c\0\0\0\0\0\0\0\x04\0Bolt";
        [first, label, b"\x0a\0\0\0"].concat()
    };
    let mut word = vec![0; 0x400];
    word[..4].copy_from_slice(b"\xdb\xa5\x2d\0");
    word[0x18..0x20].copy_from_slice(b"\0\x03\0\0\x05\x03\0\0");
    let names = [
        "a.xls", "a.xlt", "a.doc", "a.ppt", "a.xlsx", "a.csv", "a.txt", "a.bak", "",
    ];
    for (data, format) in [
        (sheet(b"\x09\0\x04\0\x02\0\x10\0"), Format::Xls),
        (sheet(b"\x09\x02\x06\0\0\0\x10\0\0\0"), Format::Xls),
        (sheet(b"\x09\x04\x06\0\0\0\x10\0\0\0"), Format::Xls),
        // What the pages of countless programs print: version 0.
        (sheet(b"\x09\x08\x08\0\0\0\x10\0\0\0\0\0"), Format::Xls),
        (word, Format::Doc),
    ] {
        for name in names {
            let read = route(Path::new(name), &data).unwrap();
            assert_eq!(read.format, format, "{name}");
            let own = matches!(
                (name, format),
                ("a.xls", Format::Xls) | ("a.doc", Format::Doc)
            );
            let unknown = matches!(name, "a.xlt" | "a.bak" | "");
            assert_eq!(read.notice.is_none(), own || unknown, "{name}");
        }
    }
}

/// What Office programs wrote before the formats that are read here, and what others wrote.
#[test]
fn files_of_older_and_other_office_programs_say_what_they_are() {
    let said = |data: &[u8], name: &str| route(Path::new(name), data).unwrap_err().to_string();
    for (start, kind) in [
        (
            &b"\xed\xde\xad\x0b\x03\0\0\0"[..],
            "a PowerPoint 3 presentation",
        ),
        (
            b"\xfe\x37\0\x23\0\0\0\0",
            "a Word 5 document for the Macintosh",
        ),
        (
            b"\x31\xbe\0\0\0\xab\0\0",
            "a Word for DOS or Windows Write document",
        ),
        (b"\xffWPC\x40\x01\0\0\x01\x0a", "a WordPerfect document"),
        (b"\xffWPC\x10\0\0\0\x01\x16", "a WordPerfect file"),
        (b".\\\\\\ WRITER 5 \\\\\\\r\n", "a StarWriter document"),
    ] {
        let data = [start, &[0; 200]].concat();
        for name in ["old.doc", "old.ppt", "old.docx", "old", ""] {
            assert!(
                said(&data, name).contains(&format!(" is {kind}, which")),
                "{kind}: {name}"
            );
        }
    }
    for (streams, kind) in [
        (&["PP40", "Current User"][..], "a PowerPoint 4 presentation"),
        (&["StarWriterDocument"], "a StarWriter document"),
        (&["MatOST", "CONTENTS"], "a Works document"),
    ] {
        assert!(said(&compound(streams), "old.ppt").contains(&format!(" is {kind}, which")));
    }
    // PowerPoint 95 can hold a second copy for PowerPoint 97.
    let both = compound(&["PP97_DUALSTORAGE", "PP40"]);
    assert_eq!(
        route(Path::new("old.doc"), &both).unwrap().format,
        Format::Ppt
    );
    // Nothing that is known, under a name that promises something.
    let noise: Vec<u8> = (0..999u32)
        .map(|k| (k.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let said = said(&noise, "old.doc");
    assert!(
        said.contains("old.doc is not a Word 97-2003 document (DOC), and its content"),
        "{said}"
    );
}

/// Programs give the names of Office files to plain text, also to text from before Windows.
#[test]
fn text_under_an_old_office_name_is_read_as_text() {
    let format = |data: &[u8], name: &str| route(Path::new(name), data).unwrap().format;
    let dos = "Report on the shed.\r\nThe bolts are in it.\r\n".repeat(3);
    let mut padded = dos.clone().into_bytes();
    padded.resize(padded.len().next_multiple_of(128) + 128, 0x1a);
    let mut zeros = dos.clone().into_bytes();
    zeros.resize(zeros.len().next_multiple_of(512), 0);
    let struck: String = dos
        .chars()
        .flat_map(|c| {
            if c.is_alphabetic() {
                vec![c, '\u{8}', c]
            } else {
                vec![c]
            }
        })
        .collect();
    let japanese =
        "倉庫の在庫報告\r\nボルトは小屋にあります。ナットは棚の上にあります。\r\n".repeat(2);
    let russian = "ОТЧЁТ О СКЛАДЕ\r\nБолты лежат в сарае, а гайки на полке.\r\n".repeat(3);
    for data in [
        padded,
        zeros,
        struck.into_bytes(),
        encoding_rs::SHIFT_JIS.encode(&japanese).0.into_owned(),
        encoding_rs::IBM866.encode(&russian).0.into_owned(),
    ] {
        for name in [
            "old.doc", "old.xls", "old.ppt", "old.rtf", "old.docx", "old",
        ] {
            assert_eq!(format(&data, name), Format::Txt, "{name}");
        }
    }
    let table = "部品,数量,価格\r\nボルト,12,3.5\r\nナット,40,0.25\r\n座金,7,1.75\r\n".repeat(2);
    let table = encoding_rs::SHIFT_JIS.encode(&table).0.into_owned();
    assert_eq!(format(&table, "stock.xls"), Format::Csv);
    // RTF has a first word of its own, so its name proves nothing about other text.
    let page = b"<html><body><h1>Report</h1></body></html>";
    assert_eq!(format(page, "old.rtf"), Format::Html);
    assert_eq!(format(b"\r\n {\\rtf1\\ansi Hello}", "old.rtf"), Format::Rtf);
    assert_eq!(format(b"junk {\\rtf1\\ansi Hello}", "old.rtf"), Format::Rtf);
}
