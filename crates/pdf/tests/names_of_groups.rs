//! The plain text of a page with a table: the name of a group of rows stands above them.
use doctwill_pdf::PdfDocument;

/// A page with these runs, each with its place.
fn page(runs: &[(f32, f32, &str)]) -> Vec<u8> {
    // A small table with lines at the foot of the page.
    let lines = "192 400 160 36 re 192 418 160 0 re 272 400 0 36 re S\n";
    let content: String = runs
        .iter()
        .map(|(x, y, text)| format!("BT /F1 9 Tf 1 0 0 1 {x} {y} Tm ({text}) Tj ET\n"))
        .chain([lines.to_string()])
        .collect();
    let widths = ["500"; 224].join(" ");
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R\
         /Resources<</Font<</F1 5 0 R>>>>>>"
            .to_string(),
        format!(
            "<</Length {}>>\nstream\n{content}\nendstream",
            content.len() + 1
        ),
        format!(
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/FirstChar 32/LastChar 255\
             /Widths[{widths}]/Encoding/WinAnsiEncoding>>"
        ),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = String::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
    }
    let start = out.len();
    out.push_str(&format!(
        "xref\n0 6\n0000000000 65535 f \n{offsets}trailer\n<</Size 6/Root 1 0 R>>\n\
         startxref\n{start}\n%%EOF\n"
    ));
    out.into_bytes()
}

#[test]
fn the_name_of_a_group_stays_above_its_rows() {
    let rows: [(f32, &str, &[&str]); 10] = [
        (92., "Cash at the bank", &["1", "35", "36"]),
        (72., "Shares:", &[]),
        (92., "Large companies", &["270", "556", "826"]),
        (92., "Small companies", &["242", "10", "252"]),
        (92., "Other countries", &["114", "264", "378"]),
        (72., "Bonds:", &[]),
        (92., "Companies", &["12", "579", "591"]),
        (92., "Towns", &["20", "44", "64"]),
        (92., "The state", &["179", "30", "209"]),
        (92., "Houses", &["90", "8", "98"]),
    ];
    // A blank ends every field of a row with amounts, as word processors write it.
    let mut runs = Vec::new();
    for (row, (x, name, amounts)) in rows.iter().enumerate() {
        let y = 650. - 12. * row as f32;
        runs.push((*x, y, *name));
        for (column, amount) in amounts.iter().enumerate() {
            let end = 330. + 80. * column as f32;
            runs.push((end - 70., y, " "));
            runs.push((end - 4.5 * amount.len() as f32, y, *amount));
        }
    }
    runs.extend([
        (196., 423., "Copy"),
        (276., 423., "Three"),
        (196., 405., "Page"),
        (276., 405., "One"),
    ]);
    let pdf = PdfDocument::from_bytes(page(&runs)).unwrap();
    let text = pdf.extract_text(0).unwrap();
    let places: Vec<_> = rows.iter().map(|row| text.find(row.1).unwrap()).collect();
    assert!(places.is_sorted(), "{text}");
}
