//! The streams and their strings must use the same file key, including
//! when the reader makes an in-memory correction.
use super::*;
use doctwill_pdf::encryption::{
    Algorithm, compute_encryption_key, compute_owner_password_hash, compute_user_password_hash,
};
use flate2::{Compression, write::ZlibEncoder};

const TEXT: &[u8] = b"BT /F 14 Tf 20 150 Td (North quay) Tj ET";

/// One page with its parent inside a compressed object stream. The
/// cross-reference stream stays unencrypted (ISO 32000-1, 7.5.8).
fn file(width: usize, extend: bool, password: &[u8], corrupt: bool) -> Vec<u8> {
    let id = b"Dock ledger 2026";
    let owner = compute_owner_password_hash(b"editor", password, 4, width).unwrap();
    let mut key = compute_encryption_key(password, &owner, -4, id, 4, width, false).unwrap();
    let user = compute_user_password_hash(&key, id, 4).unwrap();
    if extend {
        key.resize(16, 0);
    }
    let cipher = EncryptionWriteHandler::from_key(key, Algorithm::Rc4_128, false);
    let mut pdf = b"%PDF-1.6\n".to_vec();
    let mut xref = vec![0, 0, 0, 255];
    let mut object = |n: u8, data: &[u8], stream: Option<&str>| {
        let offset = (pdf.len() as u16).to_be_bytes();
        xref.extend([1, offset[0], offset[1], 0]);
        writeln!(pdf, "{n} 0 obj").unwrap();
        if let Some(header) = stream {
            let mut raw = ZlibEncoder::new(Vec::new(), Compression::default());
            raw.write_all(data).unwrap();
            let mut stream = cipher.encrypt_stream(&raw.finish().unwrap(), n.into(), 0);
            if corrupt && n == 5 {
                stream.fill(0);
            }
            write!(
                pdf,
                "<<{header}/Filter/FlateDecode/Length {}>>\nstream\n",
                stream.len()
            )
            .unwrap();
            pdf.extend(stream);
            pdf.extend(b"\nendstream");
        } else {
            pdf.extend(data);
        }
        if n == 1 {
            // Object 2 lives at index 0 in object stream 5.
            xref.extend([2, 0, 5, 0]);
        }
        pdf.extend(b"\nendobj\n");
    };
    object(1, b"<</Type/Catalog/Pages 2 0 R>>", None);
    object(
        3,
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 250 200]/Contents 4 0 R\
         /Resources<</Font<</F<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>>>>>",
        None,
    );
    object(4, TEXT, Some(""));
    object(
        5,
        b"2 0 <</Type/Pages/Kids[3 0 R]/Count 1>>",
        Some("/Type/ObjStm/N 1/First 4"),
    );
    let mut settings = format!(
        "<</Filter/Standard/V 4/R 4/Length {}/P -4/EncryptMetadata false\
         /CF<</S<</CFM/V2/Length {width}>>>>/StmF/S/StrF/S/O",
        width * 8
    )
    .into_bytes();
    write_object(&mut settings, &Object::String(owner), &<[u8]>::to_vec).unwrap();
    settings.extend(b"/U");
    write_object(&mut settings, &Object::String(user), &<[u8]>::to_vec).unwrap();
    settings.extend(b">>");
    object(6, &settings, None);
    let offset = pdf.len();
    let [hi, lo] = (offset as u16).to_be_bytes();
    xref.extend([1, hi, lo, 0]);
    write!(
        pdf,
        "7 0 obj\n<</Type/XRef/Size 8/W[1 2 1]/Length 32/Root 1 0 R/Encrypt 6 0 R/ID"
    )
    .unwrap();
    write_object(
        &mut pdf,
        &Object::Array(vec![Object::String(id.to_vec()); 2]),
        &<[u8]>::to_vec,
    )
    .unwrap();
    pdf.extend(b">>\nstream\n");
    pdf.extend(xref);
    write!(pdf, "\nendstream\nendobj\nstartxref\n{offset}\n%%EOF\n").unwrap();
    pdf
}

#[test]
fn only_a_working_page_tree_selects_the_file_key_width() {
    for width in [5, 6, 11, 15, 16] {
        for extend in [false, true] {
            let pdf = PdfDocument::from_bytes(file(width, extend, b"", false)).unwrap();
            assert!(!pdf.requires_password().unwrap());
            assert_eq!(pdf.page_count().unwrap(), 1);
            assert!(pdf.authenticate(b"").unwrap());
            let id = ObjectRef::new(4, 0);
            let mut update = Update::new(&pdf).unwrap();
            assert_eq!(update.stream(id).unwrap(), TEXT);
            assert_eq!(pdf.get_page_content_data(0).unwrap(), TEXT);
            update.replace_stream(id, b"q Q".to_vec());
            let updated = update.open(1).unwrap();
            assert_eq!(updated.get_page_content_data(0).unwrap(), b"q Q");
        }
    }
}

#[test]
fn neither_a_locked_nor_a_broken_tree_is_an_empty_document() {
    let pdf = PdfDocument::from_bytes(file(8, true, b"restricted", false)).unwrap();
    assert!(pdf.requires_password().unwrap());
    assert!(Update::new(&pdf).is_none());
    let pdf = PdfDocument::from_bytes(file(8, true, b"", true)).unwrap();
    assert!(!pdf.requires_password().unwrap());
    assert!(pdf.page_count().is_err());
}
