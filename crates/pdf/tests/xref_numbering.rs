//! Subsections of a classic cross-reference table: who names which object.
use doctwill_pdf::PdfDocument;

/// A one-page document whose objects are listed in a single subsection
/// declared as starting at `first`, with object 0's entry written first.
fn document(first: u32) -> Vec<u8> {
    let content = b"BT /F1 12 Tf 72 700 Td (Board minutes) Tj ET";
    let objects: [Vec<u8>; 5] = [
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_vec(),
        [
            format!("<</Length {}>>\rstream\r", content.len()).into_bytes(),
            content.to_vec(),
            b"\rendstream".to_vec(),
        ]
        .concat(),
        b"<</Type/Page/Parent 4 0 R/MediaBox[0 0 612 792]/Contents 2 0 R\
          /Resources<</Font<</F1 1 0 R>>>>>>"
            .to_vec(),
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>".to_vec(),
        b"<</Type/Catalog/Pages 4 0 R>>".to_vec(),
    ];
    let mut out = b"%PDF-1.3\r".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\r", i + 1).bytes());
        out.extend(body);
        out.extend(b"\rendobj\r");
    }
    let start = out.len();
    out.extend(format!("xref\r{first} 6\r0000000000 65535 f \r").bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \r").bytes());
    }
    out.extend(format!("trailer\r<</Size 6/Root 5 0 R>>\rstartxref\r{start}\r%%EOF\r").bytes());
    out
}

#[test]
fn a_subsection_numbered_from_one_that_lists_object_zero_first() {
    // Read as declared, the catalog's entry would lead to the page tree.
    let pdf = PdfDocument::from_bytes(document(1)).unwrap();
    assert_eq!(pdf.page_count().unwrap(), 1);
    assert!(pdf.extract_text(0).unwrap().contains("Board minutes"));
    let right = PdfDocument::from_bytes(document(0)).unwrap();
    assert_eq!(right.extract_text(0).unwrap(), pdf.extract_text(0).unwrap());
}

#[test]
fn subsections_at_the_end_of_the_numbers_do_not_wrap() {
    // Object numbers are u32; the entries after the last number are dropped.
    for first in [u32::MAX - 1, u32::MAX] {
        let data = String::from_utf8(document(0)).unwrap();
        let data = data.replace(
            "xref\r0 6\r",
            &format!("xref\r0 1\r0000000000 65535 f \r{first} 5\r"),
        );
        let pdf = PdfDocument::from_bytes(data.into_bytes()).unwrap();
        // The table names no catalog, so the objects are found by scanning.
        assert_eq!(pdf.page_count().unwrap(), 1);
    }
}
