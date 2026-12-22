use super::*;
use crate::Services;
use aes::cipher::BlockCipherEncrypt;
use doctwill_core::{Format, Options, sha256};
use std::{io::Write, path::Path};
use zip::{ZipWriter, write::SimpleFileOptions};

// Independently computed with SHA-1, salt 00..0F and the fixed default
// or "different", respectively ([MS-OFFCRYPTO] §2.3.4.7).
const DEFAULT: u128 = 0xa8174295e8b270d10580d3578390fd5e;
const OTHER: u128 = 0x7e656fb834a73a7439aa40501ab2e9b5;

fn workbook() -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut part = |name: &str, data: &str| {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    };
    part(
        "[Content_Types].xml",
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#,
    );
    part(
        "xl/workbook.xml",
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Tide" sheetId="1" r:id="rId1"/><sheet name="internal" sheetId="2" state="hidden" r:id="rId2"/></sheets></workbook>"#,
    );
    part(
        "xl/_rels/workbook.xml.rels",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
    );
    for (sheet, text) in [(1, "Harbour"), (2, "internal note")] {
        part(
            &format!("xl/worksheets/sheet{sheet}.xml"),
            &format!(
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{text}</t></is></c></row></sheetData></worksheet>"#
            ),
        );
    }
    zip.finish().unwrap().into_inner()
}

fn wrap(key: u128, raw: &[u8], change: impl FnOnce(&mut [u8], &mut [u8])) -> Vec<u8> {
    let cipher = Aes128::new(&key.to_be_bytes().into());
    let encrypt = |data: &[u8]| {
        let mut v = data.to_vec();
        v.resize(v.len().next_multiple_of(16), 0);
        for block in v.as_chunks_mut::<16>().0 {
            cipher.encrypt_block(block.into());
        }
        v
    };
    let provider = "Microsoft Enhanced RSA and AES Cryptographic Provider\0";
    let mut info = vec![3, 0, 2, 0];
    for value in [
        36,
        32 + 2 * provider.len() as u32,
        36,
        0,
        0x660e,
        0x8004,
        128,
        24,
        0,
        0,
    ] {
        info.extend(value.to_le_bytes());
    }
    info.extend(provider.encode_utf16().flat_map(u16::to_le_bytes));
    info.extend(16u32.to_le_bytes());
    info.extend(0..16);
    info.extend(encrypt(&[17; 16]));
    info.extend(20u32.to_le_bytes());
    info.extend(encrypt(&Sha1::digest([17; 16])));
    let mut data = (raw.len() as u64).to_le_bytes().to_vec();
    data.extend(encrypt(raw));
    change(&mut info, &mut data);
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for (name, bytes) in [("EncryptedPackage", data), ("EncryptionInfo", info)] {
        file.create_stream(name).unwrap().write_all(&bytes).unwrap();
    }
    file.flush().unwrap();
    file.into_inner().into_inner()
}

#[test]
fn document_and_index_keep_source_identity_and_visibility() {
    let bytes = wrap(DEFAULT, &workbook(), |_, _| {});
    let path = Path::new("levels.xlsx");
    let services = Services::default();
    let doc = services
        .load(path, bytes.clone(), Options::default())
        .unwrap();
    assert_eq!(doc.metadata.sha256, sha256(&bytes));
    assert_eq!(doc.metadata.size_bytes, bytes.len());
    assert_eq!(doc.metadata.format, Format::Xlsx);
    assert!(doc.content.contains("Harbour") && !doc.content.contains("internal"));
    let index = services
        .workbook(path, bytes, Options::default(), 512, &str::len)
        .unwrap();
    assert_eq!(index.document.metadata.sha256, doc.metadata.sha256);
    assert!(index.packets.iter().any(|p| p.text.contains("Harbour")));
    assert!(index.packets.iter().all(|p| !p.text.contains("internal")));
}

#[test]
fn verification_precedes_package_allocation_and_requires_a_workbook() {
    let raw = workbook();
    let locked = wrap(OTHER, &raw, |_, _| {});
    let limited = Limits {
        max_archive_bytes: 1,
        ..Limits::default()
    };
    assert!(open(&locked, limited).unwrap().is_none());
    let path = Path::new("stock.xlsx");
    let refusal =
        "stock.xlsx is protected by a password. Save a copy without the password and read that";
    for bytes in [
        locked,
        wrap(DEFAULT, &raw, |info, _| info[info.len() - 32] ^= 1),
        wrap(DEFAULT, &raw, |info, _| info[2] = 4),
        wrap(DEFAULT, &raw, |info, _| info[8..12].fill(255)),
        wrap(DEFAULT, &raw, |_, data| data[..8].fill(255)),
        wrap(DEFAULT, &raw, |_, data| {
            data[..8].copy_from_slice(&1u64.to_le_bytes())
        }),
        wrap(DEFAULT, b"plain text", |_, _| {}),
    ] {
        assert!(matches!(crate::route::route(path,&bytes), Err(Error::Invalid(s)) if s==refusal));
    }
    let bytes = wrap(DEFAULT, &raw, |_, _| {});
    assert!(matches!(
        open(&bytes, limited),
        Err(Error::Limit("max_archive_bytes", 1))
    ));
    let shared = Options {
        limits: Limits {
            max_archive_bytes: raw.len().next_multiple_of(16),
            ..Limits::default()
        },
        ..Options::default()
    };
    assert!(matches!(
        Services::default().load(path, bytes.clone(), shared),
        Err(Error::Limit("max_archive_bytes", _))
    ));
    let options = Options {
        limits: Limits {
            max_cells: 0,
            ..Limits::default()
        },
        ..Options::default()
    };
    let doc = Services::default().load(path, bytes, options).unwrap();
    let left = |warning: &String| warning.contains("max_cells (0) is reached");
    assert!(doc.warnings.iter().any(left), "{:?}", doc.warnings);
}
