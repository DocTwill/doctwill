//! In-memory Word 97 files with one character run per picture anchor.
use super::{append, make_with, put};
use crate::{Answer, Recognizer, Services};
use doctwill_core::{Document, Options, Result};
use std::{
    io::{Cursor, Write},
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

#[test]
fn a_floating_picture_is_hidden_by_its_anchor_or_its_drawing() {
    for (vanish, flags, expected) in [(1, 0, 0), (0, 0x20002, 0), (0, 2, 1), (0, 0, 1)] {
        let data = png(108);
        let doc = extract(make(
            "\x08P",
            &[vec![0x55, 8, 1, 0x3c, 8, vanish]],
            &data,
            |doc, table| {
                let mut plc = [0; 34];
                put(&mut plc, 4, 3);
                put(&mut plc, 8, 107);
                append(doc, table, 0x1da, &plc);
                let mut entry = vec![0; 36];
                entry[2..18].fill(7);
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
            },
        ));
        assert_eq!(doc.images.len(), expected);
        assert_eq!(
            doc.metadata.fields.contains_key("hidden_content"),
            expected == 0
        );
    }
}
