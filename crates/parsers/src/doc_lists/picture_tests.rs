//! In-memory Word 97 files with one character run per picture anchor.
use super::{append, make_with, put};
use crate::{Answer, Recognizer, Services};
use doctwill_core::{Document, Options, Result};
use std::{
    io::{Cursor, Seek, SeekFrom, Write},
    path::Path,
    sync::{Arc, Mutex},
};

fn record(tag: u16, header: u16, data: &[u8]) -> Vec<u8> {
    let mut record = Vec::new();
    record.extend(header.to_le_bytes());
    record.extend(tag.to_le_bytes());
    record.extend((data.len() as u32).to_le_bytes());
    record.extend(data);
    record
}

fn png(width: u32) -> Vec<u8> {
    let image = image::RgbImage::from_fn(width, 80, |x, y| {
        image::Rgb([if (x + y) % 5 > 1 { 255 } else { 0 }; 3])
    });
    let mut png = Cursor::new(vec![]);
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let mut data = vec![7; 17];
    data.extend(png.into_inner());
    record(0xf01e, 0x6e00, &data)
}

fn picture(width: u32) -> Vec<u8> {
    let mut data = vec![0; 68];
    data[4] = 68;
    data[6] = 0x64;
    data.extend(record(0xf004, 15, &[]));
    data.extend(png(width));
    let len = data.len();
    put(&mut data, 0, len);
    data
}

fn make(
    text: &str,
    runs: &[Vec<u8>],
    data: &[u8],
    extra: impl FnOnce(&mut [u8], &mut Vec<u8>),
) -> Vec<u8> {
    let bytes = make_with(&[(text, 0, 0, false)], vec![], &[], |doc, table| {
        // No list information is necessary to resolve a picture.
        doc[0x2e2..0x2f2].fill(0);
        let n = runs.len();
        let mut page = [0; 512];
        let end = 2048 + 2 * (text.encode_utf16().count() + 1);
        page[511] = (n + 1) as u8;
        for (i, props) in runs.iter().enumerate() {
            put(&mut page, 4 * i, 2048 + 2 * i);
            let start = 464 - 40 * i;
            page[4 * (n + 2) + i] = (start / 2) as u8;
            page[start] = props.len() as u8;
            page[start + 1..start + 1 + props.len()].copy_from_slice(props);
        }
        put(&mut page, 4 * n, 2048 + 2 * n);
        put(&mut page, 4 * (n + 1), end);
        doc[3584..].copy_from_slice(&page);
        let mut plc = [0; 12];
        put(&mut plc, 0, 2048);
        put(&mut plc, 4, end);
        put(&mut plc, 8, 7);
        append(doc, table, 0xfa, &plc);
        extra(doc, table);
    });
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    file.create_stream("/Data")
        .unwrap()
        .write_all(data)
        .unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn run(offset: usize, extra: &[u8]) -> Vec<u8> {
    let mut props = vec![0x55, 8, 1, 3, 0x6a];
    props.extend((offset as u32).to_le_bytes());
    props.extend(extra);
    props
}

fn extract(bytes: Vec<u8>) -> Document {
    Services::default()
        .load(
            Path::new("pictures.doc"),
            bytes,
            Options {
                extract_images: true,
                ..Default::default()
            },
        )
        .unwrap()
}

#[derive(Default)]
struct Reader(Mutex<Vec<u32>>);
impl Recognizer for Reader {
    fn identity(&self) -> Option<String> {
        None
    }
    fn recognize(&self, png: &[u8], _: &[Vec<u8>]) -> Result<Answer> {
        let width = image::load_from_memory(png).unwrap().width();
        self.0.lock().unwrap().push(width);
        Ok(Answer {
            text: format!("seen {width}"),
            ..Default::default()
        })
    }
}

#[test]
fn neither_deleted_nor_hidden_pictures_reach_extraction_or_ocr() {
    let first = picture(110);
    let second = picture(120);
    let third = picture(130);
    let runs = [
        run(0, &[0x3c, 8, 1]),
        run(first.len(), &[0, 8, 1]),
        run(first.len() + second.len(), &[0x3c, 8, 0]),
    ];
    let data = [first, second, third].concat();
    let bytes = make("\x01\x01\x01合同", &runs, &data, |_, _| {});
    let doc = super::load(bytes.clone());
    assert_eq!(doc.metadata.fields["hidden_content"]["pictures"], 2);
    let doc = extract(bytes.clone());
    assert_eq!(doc.images.len(), 1);
    assert_eq!(doc.images[0].width, 130);
    let spy = Arc::new(Reader::default());
    let services = Services {
        ocr: Some(spy.clone()),
        ..Default::default()
    };
    let doc = services
        .load(
            Path::new("pictures.doc"),
            bytes,
            Options {
                force_ocr: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(doc.metadata.fields["hidden_content"]["pictures"], 2);
    assert_eq!(*spy.0.lock().unwrap(), [130]);
}

#[test]
fn visible_reuse_and_unmapped_images_stay_in_the_document() {
    let data = picture(125);
    let doc = extract(make(
        "\x01\x01réutilisé",
        &[run(0, &[0x3c, 8, 1]), run(0, &[])],
        &data,
        |_, _| {},
    ));
    assert_eq!(doc.images.len(), 1);
    assert_eq!(doc.metadata.fields["hidden_content"]["pictures"], 1);
    for (text, props) in [
        ("\x01A", run(30, &[0x3c, 8, 1])),
        ("\x01B", run(0, &[6, 8, 1, 0x3c, 8, 1])),
        ("\x01C", run(0, &[0x55, 8, 0, 0x3c, 8, 1])),
        ("技D", run(0, &[0x3c, 8, 1])),
        ("\x01E", run(0, &[0x3c, 8, 1, 0x3c, 8, 0])),
    ] {
        let doc = extract(make(text, &[props], &data, |_, _| {}));
        assert_eq!(doc.images.len(), 1, "{text}");
        assert!(!doc.metadata.fields.contains_key("hidden_content"));
    }
}

#[test]
fn character_style_and_piece_properties_apply_to_picture_anchors() {
    let data = picture(104);
    let style = |doc: &mut [u8], table: &mut Vec<u8>| {
        let mut sheet = vec![4, 0, 2, 0, 10, 0, 0, 0];
        let mut entry = vec![0; 14];
        entry[2..4].copy_from_slice(&0xfff2u16.to_le_bytes());
        entry[4] = 1;
        entry.extend([3, 0, 0x3c, 8, 1, 0]);
        sheet.extend((entry.len() as u16).to_le_bytes());
        sheet.extend(entry);
        append(doc, table, 0xa2, &sheet)
    };
    let doc = extract(make("\x01A", &[run(0, &[0x30, 0x4a, 1, 0])], &data, style));
    assert!(doc.images.is_empty());
    let doc = extract(make(
        "\x01B",
        &[run(0, &[0x30, 0x4a, 1, 0, 0x3c, 8, 0x81])],
        &data,
        style,
    ));
    assert_eq!(doc.images.len(), 1);
    let doc = extract(make("\x01C", &[run(0, &[])], &data, |doc, table| {
        let at = super::super::records::long(doc, 0x1a2).unwrap() as usize + 19;
        table[at..at + 2].copy_from_slice(&[0x5c << 1, 1]);
    }));
    assert!(doc.images.is_empty());
}

/// A shape with the number 107 and a picture, which its entry in the store finds at `at` of a stream.
/// The text places the shape with the number `placed`.
fn beside(
    doc: &mut [u8],
    table: &mut Vec<u8>,
    (at, uid): (usize, u8),
    flags: usize,
    placed: usize,
) {
    let mut plc = [0; 34];
    put(&mut plc, 4, 3);
    put(&mut plc, 8, placed);
    append(doc, table, 0x1da, &plc);
    let mut entry = vec![0; 36];
    entry[2..18].fill(uid);
    put(&mut entry, 28, at);
    let store = record(0xf001, 31, &record(0xf007, 2, &entry));
    let mut art = record(0xf000, 15, &store);
    let mut props = vec![4, 0x41, 1, 0, 0, 0, 0xbf, 3, 0, 0, 0, 0];
    put(&mut props, 8, flags);
    let shape = record(
        0xf004,
        15,
        &[
            record(0xf00a, 2, &[107, 0, 0, 0, 0, 0, 0, 0]),
            record(0xf00b, 0x23, &props),
        ]
        .concat(),
    );
    art.push(0);
    art.extend(record(0xf002, 15, &record(0xf003, 15, &shape)));
    append(doc, table, 0x22a, &art);
}

#[test]
fn ocr_reads_a_picture_that_floats_beside_the_text() {
    // Word keeps such a picture in the stream of the text, behind the text.
    const AT: usize = 4096;
    let cases = [
        // It shows.
        (0, 7, 0, 107, 1),
        // Its anchor is hidden text, its shape is hidden, or nothing places the shape.
        (1, 7, 0, 107, 0),
        (0, 7, 0x20002, 107, 0),
        (0, 7, 0, 108, 0),
        // What stands there is another picture.
        (0, 8, 0, 107, 0),
    ];
    for (vanish, uid, flags, placed, expected) in cases {
        let run = vec![0x55, 8, 1, 0x3c, 8, vanish];
        let bytes = make("\x08P", &[run], &[], |doc, table| {
            assert_eq!(doc.len(), AT);
            beside(doc, table, (AT, uid), flags, placed);
        });
        let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
        let mut text = file.open_stream("/WordDocument").unwrap();
        text.seek(SeekFrom::End(0)).unwrap();
        text.write_all(&png(108)).unwrap();
        drop(text);
        file.flush().unwrap();
        let bytes = file.into_inner().into_inner();
        let plain = super::load(bytes.clone());
        assert!(plain.readings.is_empty() && plain.images.is_empty());
        let spy = Arc::new(Reader::default());
        let services = Services {
            ocr: Some(spy.clone()),
            ..Default::default()
        };
        let path = Path::new("pictures.doc");
        let doc = services.load(path, bytes, Options::default()).unwrap();
        let seen = spy.0.lock().unwrap();
        assert_eq!(
            *seen,
            vec![108; expected],
            "{vanish} {uid} {flags} {placed}"
        );
        assert_eq!(doc.content.contains("seen 108"), expected == 1);
        assert_eq!(doc.readings.len(), expected);
    }
}

#[test]
fn a_floating_picture_is_hidden_by_its_anchor_or_its_drawing() {
    for (vanish, flags, expected) in [(1, 0, 0), (0, 0x20002, 0), (0, 2, 1), (0, 0, 1)] {
        let data = png(108);
        let run = vec![0x55, 8, 1, 0x3c, 8, vanish];
        let doc = extract(make("\x08P", &[run], &data, |doc, table| {
            beside(doc, table, (0, 7), flags, 107);
        }));
        assert_eq!(doc.images.len(), expected);
        assert_eq!(
            doc.metadata.fields.contains_key("hidden_content"),
            expected == 0
        );
    }
}

fn emf_record(kind: u32, payload: &[u8]) -> Vec<u8> {
    let pad = (4 - (payload.len() % 4)) % 4;
    let size = (8 + payload.len() + pad) as u32;
    let mut out = Vec::with_capacity(size as usize);
    out.extend(kind.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(payload);
    out.resize(size as usize, 0);
    out
}

fn emf_text(text: &str) -> Vec<u8> {
    let mut font = Vec::new();
    font.extend(1u32.to_le_bytes());
    font.extend((-20i32).to_le_bytes());
    font.extend([0i32; 3].into_iter().flat_map(i32::to_le_bytes));
    font.extend(400i32.to_le_bytes());
    font.extend([0u8; 8]);
    let mut face = [0u8; 64];
    for (i, u) in "Arial".encode_utf16().enumerate() {
        face[2 * i..2 * i + 2].copy_from_slice(&u.to_le_bytes());
    }
    font.extend(face);
    let create_font = emf_record(82, &font);
    let select_font = emf_record(37, &1u32.to_le_bytes());

    let units: Vec<u16> = text.encode_utf16().collect();
    let mut raw: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    let pad = (4 - (raw.len() % 4)) % 4;
    raw.resize(raw.len() + pad, 0);
    let mut ext = Vec::new();
    for v in [0i32, 0, 319, 159] {
        ext.extend(v.to_le_bytes());
    }
    ext.extend(1u32.to_le_bytes());
    ext.extend(1.0f32.to_le_bytes());
    ext.extend(1.0f32.to_le_bytes());
    ext.extend(10i32.to_le_bytes());
    ext.extend(40i32.to_le_bytes());
    ext.extend((units.len() as u32).to_le_bytes());
    ext.extend(76u32.to_le_bytes());
    ext.extend(0u32.to_le_bytes());
    ext.extend([0i32; 4].into_iter().flat_map(i32::to_le_bytes));
    ext.extend(((76 + raw.len()) as u32).to_le_bytes());
    ext.extend(raw);
    for _ in 0..units.len() {
        ext.extend(10u32.to_le_bytes());
    }
    let text_rec = emf_record(84, &ext);
    let eof = emf_record(
        14,
        &[0u32, 16, 20]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    let body = [create_font, select_font, text_rec, eof].concat();

    let mut head = Vec::new();
    for v in [0i32, 0, 319, 159, 0, 0, 8467, 4233] {
        head.extend(v.to_le_bytes());
    }
    head.extend(b" EMF");
    head.extend(0x10000u32.to_le_bytes());
    head.extend(((88 + body.len()) as u32).to_le_bytes());
    head.extend(5u32.to_le_bytes());
    head.extend(12u16.to_le_bytes());
    head.extend(0u16.to_le_bytes());
    for v in [0u32, 0, 0] {
        head.extend(v.to_le_bytes());
    }
    for v in [960i32, 960, 254, 254] {
        head.extend(v.to_le_bytes());
    }
    [emf_record(1, &head), body].concat()
}

fn emf_blip(emf: &[u8]) -> Vec<u8> {
    let mut body = vec![7u8; 16];
    body.extend((emf.len() as u32).to_le_bytes());
    for v in [0i32, 0, 320, 160, 320, 160] {
        body.extend(v.to_le_bytes());
    }
    body.extend((emf.len() as u32).to_le_bytes());
    body.extend([0xfe, 0xfe]);
    body.extend(emf);
    record(0xf01a, 0x3d4 << 4, &body)
}

fn emf_picf(
    emf: &[u8],
    goal: (i16, i16),
    picmid_crop_right: i16,
    fopt_crop: Option<i32>,
) -> Vec<u8> {
    let mut data = vec![0u8; 68];
    data[4] = 68;
    data[6] = 0x64;
    data[28..30].copy_from_slice(&goal.0.to_le_bytes());
    data[30..32].copy_from_slice(&goal.1.to_le_bytes());
    data[32..34].copy_from_slice(&1000u16.to_le_bytes());
    data[34..36].copy_from_slice(&1000u16.to_le_bytes());
    data[40..42].copy_from_slice(&picmid_crop_right.to_le_bytes());
    let sp_body = if let Some(crop) = fopt_crop {
        let mut props = Vec::new();
        props.extend(0x0103u16.to_le_bytes());
        props.extend((crop as u32).to_le_bytes());
        record(0xf00b, (1 << 4) | 3, &props)
    } else {
        Vec::new()
    };
    data.extend(record(0xf004, 15, &sp_body));
    data.extend(emf_blip(emf));
    let len = data.len();
    put(&mut data, 0, len);
    data
}

#[test]
fn binary_doc_reads_uncropped_metafiles_and_withholds_cropped_or_zero_size() {
    // Uncropped inline EMF -> text extracted.
    let ok = emf_picf(&emf_text("SEENdoc"), (2000, 1000), 0, None);
    let doc = super::load(make("\x01Intro", &[run(0, &[])], &ok, |_, _| {}));
    assert!(doc.content.contains("Intro") && doc.content.contains("SEENdoc"));
    assert!(!doc.metadata.fields.contains_key("incomplete"));

    // Cropped via PICMID dxaCropRight -> withheld.
    let picmid_crop = emf_picf(&emf_text("LEAKpicmid"), (2000, 1000), 200, None);
    let doc = super::load(make("\x01Intro", &[run(0, &[])], &picmid_crop, |_, _| {}));
    assert!(!doc.content.contains("LEAKpicmid"));
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("parts of it may be hidden"))
    );

    // Cropped via Escher FOPT cropFromRight (0x0103) -> withheld.
    let fopt_crop = emf_picf(&emf_text("LEAKfopt"), (2000, 1000), 0, Some(6554));
    let doc = super::load(make("\x01Intro", &[run(0, &[])], &fopt_crop, |_, _| {}));
    assert!(!doc.content.contains("LEAKfopt"));
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("parts of it may be hidden"))
    );

    // Zero-size PICMID (dxaGoal == 0) -> withheld.
    let zero = emf_picf(&emf_text("LEAKzero"), (0, 1000), 0, None);
    let doc = super::load(make("\x01Intro", &[run(0, &[])], &zero, |_, _| {}));
    assert!(!doc.content.contains("LEAKzero"));
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("parts of it may be hidden"))
    );

    // Floating EMF: uncropped positive FSPA -> read; zero-size FSPA or FOPT crop -> withheld.
    for (bounds, crop, expected_seen) in [
        ([0i32, 0, 2000, 1000], None, true),
        ([0i32, 0, 0, 1000], None, false),
        ([0i32, 0, 2000, 1000], Some(6554), false),
    ] {
        let data = emf_blip(&emf_text("FLOATdoc"));
        let doc = super::load(make("\x08P", &[vec![0x55, 8, 1]], &data, |doc, table| {
            let mut plc = [0u8; 34];
            put(&mut plc, 4, 3);
            put(&mut plc, 8, 107);
            for (i, v) in bounds.into_iter().enumerate() {
                plc[12 + 4 * i..16 + 4 * i].copy_from_slice(&v.to_le_bytes());
            }
            append(doc, table, 0x1da, &plc);
            let mut entry = vec![0u8; 36];
            entry[2..18].fill(7);
            let store = record(0xf001, 31, &record(0xf007, 2, &entry));
            let mut art = record(0xf000, 15, &store);
            let mut props = vec![4, 0x41, 1, 0, 0, 0];
            let mut count = 1u16;
            if let Some(c) = crop {
                props.extend(0x0103u16.to_le_bytes());
                props.extend((c as u32).to_le_bytes());
                count += 1;
            }
            let shape = record(
                0xf004,
                15,
                &[
                    record(0xf00a, 2, &[107, 0, 0, 0, 0, 0, 0, 0]),
                    record(0xf00b, (count << 4) | 3, &props),
                ]
                .concat(),
            );
            art.push(0);
            art.extend(record(0xf002, 15, &record(0xf003, 15, &shape)));
            append(doc, table, 0x22a, &art);
        }));
        assert_eq!(doc.content.contains("FLOATdoc"), expected_seen);
    }
}

#[test]
fn binary_doc_withholds_tiny_hidden_group_unanchored_and_style_hidden_metafiles() {
    // 1. Sub-point inline PICF (19x24 twips = < 1 pt, as LibreOffice writes for 0x0) -> withheld.
    let mut tiny_picf = emf_picf(&emf_text("LEAKtinypicf"), (9600, 4800), 0, None);
    tiny_picf[32..34].copy_from_slice(&2u16.to_le_bytes());
    tiny_picf[34..36].copy_from_slice(&5u16.to_le_bytes());
    let doc = super::load(make("\x01Intro", &[run(0, &[])], &tiny_picf, |_, _| {}));
    assert!(!doc.content.contains("LEAKtinypicf"));
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("parts of it may be hidden"))
    );

    // 2. Sub-point floating FSPA (1x1 twip) -> withheld.
    let data = emf_blip(&emf_text("LEAKtinyfspa"));
    let doc = super::load(make("\x08P", &[vec![0x55, 8, 1]], &data, |doc, table| {
        let mut plc = [0u8; 34];
        put(&mut plc, 4, 3);
        put(&mut plc, 8, 107);
        for (i, v) in [0i32, 0, 1, 1].into_iter().enumerate() {
            plc[12 + 4 * i..16 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        append(doc, table, 0x1da, &plc);
        let mut entry = vec![0u8; 36];
        entry[2..18].fill(7);
        let store = record(0xf001, 31, &record(0xf007, 2, &entry));
        let mut art = record(0xf000, 15, &store);
        let props = vec![4, 0x41, 1, 0, 0, 0];
        let shape = record(
            0xf004,
            15,
            &[
                record(0xf00a, 2, &[107, 0, 0, 0, 0, 0, 0, 0]),
                record(0xf00b, (1 << 4) | 3, &props),
            ]
            .concat(),
        );
        art.push(0);
        art.extend(record(0xf002, 15, &record(0xf003, 15, &shape)));
        append(doc, table, 0x22a, &art);
    }));
    assert!(!doc.content.contains("LEAKtinyfspa"));

    // 3. Unanchored floating EMF (no 0x08 anchor in text!) -> must fail closed and NOT leak.
    let data = emf_blip(&emf_text("LEAKunanchored"));
    let doc = super::load(make("PlainText", &[], &data, |doc, table| {
        let mut plc = [0u8; 34];
        put(&mut plc, 4, 3);
        put(&mut plc, 8, 107);
        for (i, v) in [0i32, 0, 2000, 1000].into_iter().enumerate() {
            plc[12 + 4 * i..16 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        append(doc, table, 0x1da, &plc);
        let mut entry = vec![0u8; 36];
        entry[2..18].fill(7);
        let store = record(0xf001, 31, &record(0xf007, 2, &entry));
        let mut art = record(0xf000, 15, &store);
        let props = vec![4, 0x41, 1, 0, 0, 0];
        let shape = record(
            0xf004,
            15,
            &[
                record(0xf00a, 2, &[107, 0, 0, 0, 0, 0, 0, 0]),
                record(0xf00b, (1 << 4) | 3, &props),
            ]
            .concat(),
        );
        art.push(0);
        art.extend(record(0xf002, 15, &record(0xf003, 15, &shape)));
        append(doc, table, 0x22a, &art);
    }));
    assert!(!doc.content.contains("LEAKunanchored"));

    // 4. Floating EMF inside a hidden Escher group (fHidden on group shape) -> must NOT leak.
    let data = emf_blip(&emf_text("LEAKdocgroup"));
    let doc = super::load(make("\x08P", &[vec![0x55, 8, 1]], &data, |doc, table| {
        let mut plc = [0u8; 34];
        put(&mut plc, 4, 3);
        put(&mut plc, 8, 200);
        for (i, v) in [0i32, 0, 2000, 1000].into_iter().enumerate() {
            plc[12 + 4 * i..16 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        append(doc, table, 0x1da, &plc);
        let mut entry = vec![0u8; 36];
        entry[2..18].fill(7);
        let store = record(0xf001, 31, &record(0xf007, 2, &entry));
        let mut art = record(0xf000, 15, &store);
        let patriarch = record(0xf004, 15, &record(0xf00a, 2, &[1, 0, 0, 0, 0x05, 0, 0, 0]));
        let mut grp_props = vec![0xbf, 3, 0, 0, 0, 0];
        put(&mut grp_props, 2, 0x20002);
        let grp_head = record(
            0xf004,
            15,
            &[
                record(0xf00a, 2, &[200, 0, 0, 0, 0x01, 0, 0, 0]),
                record(0xf00b, (1 << 4) | 3, &grp_props),
            ]
            .concat(),
        );
        let child_anchor: Vec<u8> = [0i32, 0, 1000, 1000]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect();
        let child_shape = record(
            0xf004,
            15,
            &[
                record(0xf00a, 2, &[201, 0, 0, 0, 0x02, 0, 0, 0]),
                record(0xf00b, (1 << 4) | 3, &[4, 0x41, 1, 0, 0, 0]),
                record(0xf00f, 0, &child_anchor),
            ]
            .concat(),
        );
        let inner_grp = record(0xf003, 15, &[grp_head, child_shape].concat());
        art.push(0);
        art.extend(record(
            0xf002,
            15,
            &record(0xf003, 15, &[patriarch, inner_grp].concat()),
        ));
        append(doc, table, 0x22a, &art);
    }));
    assert!(!doc.content.contains("LEAKdocgroup"));

    // 5. Vanished inline picture character (sprmCFVanish=1) & hidden character style (STSH) -> 0 LEAK.
    let ok_v = emf_picf(&emf_text("LEAKvanish01"), (2000, 1000), 0, None);
    let doc = super::load(make("\x01Body", &[run(0, &[0x3c, 8, 1])], &ok_v, |_, _| {}));
    assert!(!doc.content.contains("LEAKvanish01"));
    assert_eq!(doc.metadata.fields["hidden_content"]["pictures"], 1);

    let ok_s = emf_picf(&emf_text("LEAKcharstyle"), (2000, 1000), 0, None);
    let style = |doc: &mut [u8], table: &mut Vec<u8>| {
        let mut sheet = vec![4, 0, 2, 0, 10, 0, 0, 0];
        let mut entry = vec![0; 14];
        entry[2..4].copy_from_slice(&0xfff2u16.to_le_bytes());
        entry[4] = 1;
        entry.extend([3, 0, 0x3c, 8, 1, 0]);
        sheet.extend((entry.len() as u16).to_le_bytes());
        sheet.extend(entry);
        append(doc, table, 0xa2, &sheet)
    };
    let doc = super::load(make(
        "\x01Body",
        &[run(0, &[0x30, 0x4a, 1, 0])],
        &ok_s,
        style,
    ));
    assert!(!doc.content.contains("LEAKcharstyle"));
    assert_eq!(doc.metadata.fields["hidden_content"]["pictures"], 1);
}
