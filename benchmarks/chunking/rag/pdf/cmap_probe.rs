//! Black-box check of the pinned font decoder. This code builds inputs only.
use pdf_oxide::fonts::cmap::parse_tounicode_cmap;

fn main() {
    let codes = (0x30u32..=0x47).collect::<Vec<_>>();
    let values = codes
        .iter()
        .map(|c| format!("<{c:04X}>"))
        .collect::<Vec<_>>();
    println!("destinations_per_line,inline,correct,missing,incorrect,zero,capital_a");
    for width in [0, 1, 2, 3, 4, 8, 24] {
        let body = if width == 0 {
            values.join(" ")
        } else {
            let lines = values
                .chunks(width)
                .map(|row| row.join(" "))
                .collect::<Vec<_>>();
            format!("\n{}\n", lines.join("\n"))
        };
        let stream = format!("1 beginbfrange\n<30> <47> [{body}]\nendbfrange\n");
        let map = parse_tounicode_cmap(stream.as_bytes()).expect("valid test stream");
        let mut correct = 0;
        let mut absent = 0;
        for c in &codes {
            match map.get(c) {
                Some(s) if s == char::from_u32(*c).unwrap().to_string() => correct += 1,
                None => absent += 1,
                Some(_) => {}
            }
        }
        let glyph = |code| map.get(&code).map_or(String::new(), |s| s.to_string());
        let wrong = codes.len() - correct - absent;
        println!(
            "{},{},{correct},{absent},{wrong},{},{}",
            if width == 0 { 24 } else { width },
            width == 0,
            glyph(0x30),
            glyph(0x41)
        );
    }
}
