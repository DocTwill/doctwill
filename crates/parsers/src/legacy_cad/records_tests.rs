//! Drawings written here record by record, as AutoCAD 2.6 stored them.
use super::super::cad;
use doctwill_core::{Builder, Error, Format, Kind, Limits, Source};
use serde_json::{Value, json};
use std::path::Path;

const LINE: u8 = 1;
const TEXT: u8 = 7;
const BLOCK: u8 = 12;
const BLOCK_END: u8 = 13;
const INSERT: u8 = 14;
const ATTRIBUTE: u8 = 16;
const SEQUENCE_END: u8 = 17;
const JUMP: u8 = 18;
const POLYLINE: u8 = 19;
const VERTEX: u8 = 20;
const DIMENSION: u8 = 23;
const ERASED: u8 = 0x80;

const MODEL: usize = 100;

#[derive(Default)]
struct File {
    version: &'static str,
    model: Vec<u8>,
    definitions: Vec<u8>,
    moved: Vec<u8>,
    blocks: Vec<(&'static str, usize)>,
}

fn reals(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn string(value: &[u8]) -> Vec<u8> {
    let size = value.len() as u16 + 1;
    [&size.to_le_bytes()[..], value, b"\0"].concat()
}

fn sized(kind: u8, mode: u8, body: &[u8]) -> Vec<u8> {
    let size = body.len() as u16 + 4;
    [&[kind, mode], &size.to_le_bytes()[..], body].concat()
}

/// A record on a layer of the table, with the options its fields need.
fn record(kind: u8, mode: u8, layer: u16, options: u16, fields: &[&[u8]]) -> Vec<u8> {
    let head = [layer.to_le_bytes(), options.to_le_bytes()].concat();
    sized(kind, mode, &[&head[..], &fields.concat()].concat())
}

fn jump(address: usize) -> Vec<u8> {
    sized(JUMP, 0, &(address as u32).to_le_bytes())
}

fn text(value: &[u8]) -> Vec<u8> {
    record(TEXT, 0, 0, 0, &[&reals(&[1., 2., 0.5]), &string(value)])
}

fn line(layer: u16) -> Vec<u8> {
    record(LINE, 0, layer, 0, &[&reals(&[0., 0., 3., 4.])])
}

impl File {
    fn new(records: &[Vec<u8>]) -> Self {
        Self {
            version: "AC1003",
            model: records.concat(),
            ..Default::default()
        }
    }
    fn bytes(&self) -> Vec<u8> {
        let name = |name: &str| {
            let mut row = [0; 33];
            row[1..=name.len()].copy_from_slice(name.as_bytes());
            row.to_vec()
        };
        let layer = |title, flag: u8, color: i16| {
            let mut row = name(title);
            row[0] = flag;
            [row, [color, 0].map(i16::to_le_bytes).concat()].concat()
        };
        let mut style = name("STANDARD");
        style.resize(130, 0);
        let blocks = self.blocks.iter().map(|(title, start)| {
            let start = 0x4000_0000 + *start as u32;
            [name(title), start.to_le_bytes().to_vec()].concat()
        });
        let tables = [
            (37, blocks.collect::<Vec<_>>()),
            (
                37,
                vec![
                    layer("0", 0, 7),
                    layer("WALLS", 0, 1),
                    layer("FROZEN", 1, 2),
                    layer("OFF", 0, -3),
                ],
            ),
            (130, vec![style]),
            (33, vec![name("CONTINUOUS")]),
            (33, vec![]),
        ];
        let mut data = self.version.as_bytes().to_vec();
        data.resize(20, 0);
        let mut at = MODEL + self.model.len();
        let mut rows = Vec::new();
        let mut headers = Vec::new();
        for (size, table) in tables {
            headers.extend(
                [size as u16, table.len() as u16, 0]
                    .map(u16::to_le_bytes)
                    .concat(),
            );
            headers.extend((at as u32).to_le_bytes());
            at += size * table.len();
            rows.extend(table.concat());
        }
        let moved = at + self.definitions.len();
        for value in [
            MODEL,
            MODEL + self.model.len(),
            at,
            self.definitions.len() | 0x4000_0000,
            moved,
            self.moved.len() | 0x8000_0000,
        ] {
            data.extend((value as u32).to_le_bytes());
        }
        data.extend(headers);
        data.resize(MODEL, 0);
        [&data, &self.model, &rows, &self.definitions, &self.moved]
            .map(|v| &v[..])
            .concat()
    }
}

fn parse(data: Vec<u8>, encoding: Option<&str>, limits: Limits) -> doctwill_core::Result<Builder> {
    let mut out = Builder::new(Path::new("a.dwg"), Format::Dwg, &data, limits)?;
    cad::parse(&mut out, data, encoding)?;
    Ok(out)
}

fn read(file: &File) -> Builder {
    parse(file.bytes(), None, Limits::default()).unwrap()
}

/// The texts a reader sees, in reading order.
fn lines(out: &Builder) -> Vec<&str> {
    let blocks = out.doc.blocks.iter();
    let texts = blocks.filter(|b| b.kind == Kind::Text && matches!(b.source, Source::Cad { .. }));
    texts.filter_map(|b| out.doc.block_text(b)).collect()
}

/// The record of each placed object, from the first line of its block.
fn records(out: &Builder) -> Vec<Value> {
    let blocks = out.doc.blocks.iter();
    let placed =
        blocks.filter(|b| b.kind == Kind::Record && matches!(b.source, Source::Cad { .. }));
    placed
        .filter_map(|b| serde_json::from_str(out.doc.block_text(b)?.lines().next()?).ok())
        .collect()
}

/// Warnings apart from the one on handles, which every drawing of this age has.
fn losses(out: &Builder) -> Vec<&str> {
    let warnings = out.doc.warnings.iter().map(String::as_str);
    warnings
        .filter(|w| !w.contains("no handle in the file"))
        .collect()
}

#[test]
fn records_keep_their_text_layer_and_position() {
    let file = File::new(&[
        text(b"%%uPUMP%%u 90%%d ^ 5"),
        line(1),
        // Invisible objects are left out as in every other drawing.
        line(2),
        line(3),
        [&[LINE | ERASED][..], &line(0)[1..]].concat(),
        // Color, linetype and elevation come before the geometry.
        record(
            LINE,
            7,
            0,
            0,
            &[&[4, 255], &reals(&[2.5]), &reals(&[0., 0., 1., 0.])],
        ),
    ]);
    let out = read(&file);
    assert_eq!(lines(&out), ["PUMP 90° ^ 5"]);
    let placed = records(&out);
    let line = |length: i64| placed.iter().find(|r| r["length"] == length).unwrap();
    assert_eq!(line(5)["start"], json!([0, 0, 0]));
    assert_eq!(line(5)["end"], json!([3, 4, 0]));
    assert_eq!(line(5)["layer"], "WALLS");
    assert_eq!(line(1)["start"], json!([0, 0, 2.5]));
    assert_eq!(line(1)["end"], json!([1, 0, 2.5]));
    assert_eq!(placed.len(), 3);
    let cad = out.doc.cad.as_ref().unwrap();
    assert_eq!(cad["version"], "AC1003");
    assert_eq!(cad["partial"], false);
    assert_eq!(cad["occurrences"][1]["layer"], "WALLS");
    // The first record starts right after the header.
    assert_eq!(cad["occurrences"][0]["handle"], format!("{MODEL:X}"));
    assert_eq!(out.doc.metadata.fields["cad_assigned_handles"], 3);
    assert!(losses(&out).is_empty() && out.doc.warnings.len() == 1);
}

#[test]
fn blocks_are_placed_with_their_attributes() {
    let definition = |name: &[u8]| {
        [
            record(BLOCK, 0, 0, 0, &[&reals(&[1., 0.])]),
            text(name),
            record(BLOCK_END, 0, 0, 0, &[]),
        ]
        .concat()
    };
    let (old, new, picture) = (definition(b"OLD"), definition(b"M8"), definition(b"12.7"));
    let mut file = File::new(&[
        record(
            INSERT,
            0x80,
            1,
            1 | 2,
            &[&[0, 0], &reals(&[10., 20.]), &reals(&[2., 2.])],
        ),
        record(
            ATTRIBUTE,
            0,
            0,
            0,
            &[
                &reals(&[0., 0., 1.]),
                &string(b"7 bar"),
                &string(b"LIMIT"),
                &[0],
            ],
        ),
        record(SEQUENCE_END, 0, 0, 0, &[&[0; 4]]),
        record(DIMENSION, 0, 0, 0, &[&[1, 0], &reals(&[0., 0., 0., 0.])]),
    ]);
    // A block that is defined again leaves its old definition in the file, and
    // pictures of dimensions all have the same name.
    file.blocks = vec![("BOLT", old.len()), ("*D", old.len() + new.len())];
    file.definitions = [old, new, picture].concat();
    let out = read(&file);
    let mut shown = lines(&out);
    shown.sort_unstable();
    assert_eq!(
        shown,
        [
            "Block BOLT\nLIMIT = 7 bar",
            "Dimension 12.7 (measured 0)",
            "M8"
        ]
    );
    let placed = records(&out);
    assert!(
        placed
            .iter()
            .any(|r| r["type"] == "INSERT" && r["name"] == "BOLT")
    );
    assert!(!out.doc.content.contains("OLD"));
    let placed = &out.doc.cad.as_ref().unwrap()["occurrences"];
    assert_eq!(
        placed[1]["world"]["position"],
        serde_json::json!([10., 24., 0.])
    );
    assert!(losses(&out).is_empty());
}

#[test]
fn a_moved_entity_is_read_in_its_place() {
    let point = |x: f64| record(VERTEX, 0, 0, 0, &[&reals(&[x, 0.])]);
    let end = record(SEQUENCE_END, 0, 0, 0, &[&[0; 4]]);
    let mut file = File::new(&[
        text(b"first"),
        jump(0x8000_0000),
        point(1.),
        point(2.),
        end,
        text(b"last"),
    ]);
    let back = MODEL + text(b"first").len() + jump(0).len();
    let polyline = record(POLYLINE, 0x80, 0, 1, &[&[1]]);
    file.moved = [polyline, jump(back)].concat();
    let out = read(&file);
    assert_eq!(lines(&out), ["first", "last"]);
    let placed = &out.doc.cad.as_ref().unwrap()["occurrences"];
    let kinds: Vec<_> = (0..3).map(|i| placed[i]["kind"].clone()).collect();
    assert_eq!(kinds, [json!("TEXT"), json!("POLYLINE"), json!("TEXT")]);
    let outline = records(&out)
        .into_iter()
        .find(|r| r["type"] == "POLYLINE")
        .unwrap();
    assert_eq!(outline["closed"], true);
    assert_eq!(outline["vertex_count"], 2);
    assert!(losses(&out).is_empty());

    // Two jumps that lead to each other end the drawing, not the program.
    let mut file = File::new(&[text(b"first"), jump(0x8000_0000), text(b"lost")]);
    file.moved = jump(MODEL + text(b"first").len());
    assert_eq!(lines(&read(&file)), ["first"]);
    // A jump out of the file is a break at its own position.
    file.moved = jump(1 << 20);
    let at = file.bytes().len() - file.moved.len();
    let out = read(&file);
    assert_eq!(lines(&out), ["first"]);
    assert_eq!(
        losses(&out),
        [format!(
            "The records of the drawing break off at byte {at}. What follows was not read."
        )]
    );
    assert_eq!(out.doc.cad.as_ref().unwrap()["partial"], true);
}

#[test]
fn a_record_that_does_not_fit_is_counted_and_the_rest_is_read() {
    let mut longer = line(0);
    longer.push(0);
    longer[2] += 1;
    let out = read(&File::new(&[
        text(b"kept"),
        longer,
        // A layer that does not exist, a number that is none, an unknown type
        // and a vertex without its polyline.
        line(9),
        record(LINE, 0, 0, 0, &[&reals(&[0., 0., f64::NAN, 1.])]),
        record(99, 0, 0, 0, &[]),
        record(VERTEX, 0, 0, 0, &[&reals(&[0., 0.])]),
        text(b"also kept"),
    ]));
    assert_eq!(lines(&out), ["kept", "also kept"]);
    assert_eq!(
        losses(&out),
        ["Records with an unknown layout were left out: 5."]
    );
    // The copies of a repeated group are not placed, which is said.
    let out = read(&File::new(&[
        record(5, 0, 0, 0, &[]),
        text(b"seat"),
        record(6, 0, 0, 0, &[&[3, 0, 2, 0], &reals(&[1., 1.])]),
    ]));
    assert_eq!(lines(&out), ["seat"]);
    assert_eq!(
        losses(&out),
        ["Repeated groups were read once, without their copies: 1."]
    );
}

#[test]
fn the_code_page_is_stated_when_it_matters() {
    let file = File::new(&[text(b"Geh\x84use")]);
    let out = read(&file);
    assert_eq!(lines(&out), ["Gehäuse"]);
    assert!(losses(&out)[0].contains("code page 437"));
    // The second byte of the third character is the one of a caret.
    let file = File::new(&[text(b"\xb9\xcf\xaf\xc8 \xa4\x5e 5^ 6")]);
    let out = parse(file.bytes(), Some("big5"), Limits::default()).unwrap();
    assert_eq!(lines(&out), ["圖紙 乞 5^ 6"]);
    assert!(losses(&out).is_empty());
}

#[test]
fn an_unreadable_drawing_names_its_version() {
    let error = |data: &[u8]| {
        let error = parse(data.to_vec(), None, Limits::default()).err().unwrap();
        assert!(matches!(error, Error::Unsupported(_)), "{error}");
        error.to_string()
    };
    for (code, reason) in [
        ("MC0.0\0", "MC0.0 (AutoCAD 1.0) has no reader"),
        ("AC1.2\0", "AC1.2 (AutoCAD 1.2) has no reader"),
        ("AC1.40", "AC1.40 (AutoCAD 1.4) has no reader"),
        ("AC1002", "AC1002 (AutoCAD 2.5) has a header that does not"),
        ("AC1036", "AC1036 is unknown"),
    ] {
        let data = [code.as_bytes(), &[0; 200]].concat();
        let text = error(&data);
        assert!(text.contains(&format!("DWG version {reason}")), "{text}");
        assert!(text.contains("DXF"), "{text}");
    }
    assert!(error(b"%PDF-1.7").ends_with("does not start with a DWG version code"));
    assert!(error(b"").ends_with("does not start with a DWG version code"));
    // Tables that reach past the end, at every length of a valid file.
    let data = File::new(&[text(b"A"), line(0)]).bytes();
    for size in 6..data.len() {
        assert!(error(&data[..size]).contains("AC1003"));
    }
}

#[test]
fn hostile_drawings_stay_within_the_limits() {
    let limits = Limits {
        max_archive_bytes: 20_000,
        ..Limits::default()
    };
    let file = File::new(&vec![line(0); 1000]);
    let error = parse(file.bytes(), None, limits).err().unwrap();
    assert!(matches!(error, Error::Limit("max_archive_bytes", 20_000)));
    // No byte of a drawing may cause a panic.
    let file = File::new(&[text(b"A"), line(1), jump(0x8000_0000)]);
    let data = file.bytes();
    for at in 20..data.len() {
        for value in [0, 1, 0x7f, 0x80, 0xff] {
            let mut data = data.clone();
            data[at] = value;
            let _ = super::normalize(&data, None, 1 << 20);
            if value == 0xff {
                let _ = parse(data, None, Limits::default());
            }
        }
    }
}
