//! `formulas FILE...`: the formulas of each file, one JSON object per line.
use doctwill_pdf::PdfDocument;
use std::io::Write;

fn text(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out + "\""
}

fn main() {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for path in std::env::args().skip(1) {
        let Ok(doc) = PdfDocument::open(&path) else {
            eprintln!("{path}: not opened");
            continue;
        };
        for page in 0..doc.page_count().unwrap_or(0) {
            for formula in doc.formulas(page) {
                let number = formula.number.as_deref().map_or("null".into(), text);
                let _ = writeln!(
                    out,
                    "{{\"file\":{},\"page\":{},\"display\":{},\"latex\":{},\"number\":{number},\"area\":{:?},\"places\":{:?},\"doubts\":[{}],\"signs\":{}}}",
                    text(&path),
                    page + 1,
                    formula.display,
                    text(&formula.latex),
                    formula.area,
                    formula.places,
                    formula.doubts.iter().map(|doubt| format!("\"{doubt:?}\"")).collect::<Vec<_>>().join(","),
                    text(&formula.signs),
                );
            }
        }
    }
}
