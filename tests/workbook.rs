//! Passages of XLSX workbooks that are built part by part. A unit of the limit is one word here.
use doctwill::{
    Loader,
    workbook::{Packet, Workbook},
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    io::{Cursor, Write},
};
use zip::{ZipWriter, write::SimpleFileOptions};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Column names `A`, `B`, … `AA`.
fn letters(mut column: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, char::from(b'A' + (column % 26) as u8));
        if column < 26 {
            return name;
        }
        column = column / 26 - 1;
    }
}

/// One row of cells from column A on. A text that reads as a number is one, style 1 shows it with
/// a thousands separator, a star makes a text bold, an equals sign starts a formula with the
/// result 7, and an empty text leaves the cell out.
fn row(number: usize, cells: &[&str]) -> String {
    let mut xml = format!("<row r=\"{number}\">");
    for (column, text) in cells.iter().enumerate() {
        let name = format!("{}{number}", letters(column));
        if text.is_empty() {
            continue;
        }
        if let Some(formula) = text.strip_prefix('=') {
            xml += &format!("<c r=\"{name}\"><f>{formula}</f><v>7</v></c>");
            continue;
        }
        if let Some(text) = text.strip_prefix('*') {
            xml += &format!("<c r=\"{name}\" s=\"2\" t=\"inlineStr\"><is><t>{text}</t></is></c>");
            continue;
        }
        xml += &match text.parse::<f64>() {
            Ok(_) => format!("<c r=\"{name}\" s=\"1\"><v>{text}</v></c>"),
            Err(_) => format!("<c r=\"{name}\" t=\"inlineStr\"><is><t>{text}</t></is></c>"),
        };
    }
    xml + "</row>"
}

fn sheet(rows: &str, rest: &str) -> String {
    format!("<worksheet xmlns=\"{MAIN}\"><sheetData>{rows}</sheetData>{rest}</worksheet>")
}

fn package(sheets: &[(&str, String)]) -> Vec<u8> {
    with_parts(sheets, &[])
}

#[test]
fn the_callers_measurement_panic_is_preserved() {
    let bytes = package(&[("Sheet", sheet(&row(1, &["word"]), ""))]);
    let result = std::panic::catch_unwind(|| {
        let _ = Loader::default().workbook("book.xlsx", bytes, 512, &|_| panic!("caller measure"));
    });
    assert_eq!(
        result.unwrap_err().downcast_ref::<&str>(),
        Some(&"caller measure")
    );
}

/// The same with further parts.
fn with_parts(sheets: &[(&str, String)], parts: &[(&str, String)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut add = |name: &str, text: &str| {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    };
    add(
        "[Content_Types].xml",
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>",
    );
    let (mut names, mut links) = (String::new(), String::new());
    for (n, (name, xml)) in sheets.iter().enumerate() {
        let n = n + 1;
        add(&format!("xl/worksheets/sheet{n}.xml"), xml);
        names += &format!("<sheet name=\"{name}\" sheetId=\"{n}\" r:id=\"rId{n}\"/>");
        links += &format!(
            "<Relationship Id=\"rId{n}\" Type=\"{OFFICE}/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>"
        );
    }
    links += &format!("<Relationship Id=\"rId0\" Type=\"{OFFICE}/styles\" Target=\"styles.xml\"/>");
    add(
        "xl/styles.xml",
        &format!(
            "<styleSheet xmlns=\"{MAIN}\"><fonts count=\"2\"><font/><font><b/></font></fonts>\
             <cellXfs count=\"3\"><xf numFmtId=\"0\"/><xf numFmtId=\"3\" applyNumberFormat=\"1\"/>\
             <xf numFmtId=\"0\" fontId=\"1\" applyFont=\"1\"/></cellXfs></styleSheet>"
        ),
    );
    for (name, text) in parts {
        add(name, text);
    }
    add(
        "xl/workbook.xml",
        &format!(
            "<workbook xmlns=\"{MAIN}\" xmlns:r=\"{OFFICE}\"><sheets>{names}</sheets></workbook>"
        ),
    );
    let relationships = "http://schemas.openxmlformats.org/package/2006/relationships";
    add(
        "xl/_rels/workbook.xml.rels",
        &format!("<Relationships xmlns=\"{relationships}\">{links}</Relationships>"),
    );
    add(
        "_rels/.rels",
        &format!(
            "<Relationships xmlns=\"{relationships}\"><Relationship Id=\"rId1\" \
             Type=\"{OFFICE}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
        ),
    );
    zip.finish().unwrap().into_inner()
}

fn read(sheets: &[(&str, String)], size: usize) -> Workbook {
    let bytes = package(sheets);
    let book = Loader::default()
        .workbook("book.xlsx", bytes, size, &words)
        .unwrap();
    for packet in &book.packets {
        check(packet, size);
    }
    book
}

/// What holds for every passage: it fits, and its units follow one another through all of it.
fn check(packet: &Packet, size: usize) {
    assert!(words(&packet.text) <= size, "{}", packet.text);
    assert!(
        packet
            .index
            .as_deref()
            .is_none_or(|index| words(index) <= size)
    );
    let mut end = 0;
    for unit in &packet.units {
        assert!(!unit.text.trim().is_empty());
        assert!(words(&unit.text) <= size);
        assert!(unit.span.start <= end + 1 && unit.span.end > unit.span.start);
        assert!(
            packet.text.is_char_boundary(unit.span.start)
                && packet.text.is_char_boundary(unit.span.end)
        );
        assert!(unit.cites.start < unit.cites.end && unit.cites.end <= packet.evidence.len());
        end = unit.span.end;
    }
    assert!(packet.units.is_empty() || end == packet.text.len());
}

/// The values by address, as the packets hold them.
fn cells(book: &Workbook) -> BTreeMap<String, (String, Option<String>, Option<String>)> {
    let mut all = BTreeMap::new();
    for packet in &book.packets {
        for cell in book.cells(packet) {
            let name = cell.name.map(|i| packet.names[i].clone());
            let shown = cell.shown.map(str::to_owned);
            all.insert(cell.address, (cell.value.into_owned(), shown, name));
        }
    }
    all
}

fn stock(count: usize) -> String {
    let mut rows = row(1, &["Warehouse Nørrebro"]) + &row(3, &["Part", "Rack", "Pieces"]);
    for n in 0..count {
        rows += &row(
            n + 4,
            &[
                &format!("Bolzen №{n}"),
                &format!("R{}", n % 9),
                &format!("{}", 5000 + n),
            ],
        );
    }
    rows
}

#[test]
fn rows_keep_their_title_names_and_addresses() {
    let book = read(&[("Stock", sheet(&stock(40), ""))], 60);
    assert!(book.lost.is_empty());
    let count = book.packets.len();
    assert!(count > 3 && count < 20, "{count}: {}", book.packets[0].text);
    for packet in &book.packets {
        let mut lines = packet.text.lines();
        let first = lines.next().unwrap();
        assert!(
            first.starts_with("Stock!A") && first.ends_with("› Warehouse Nørrebro"),
            "{first}"
        );
        assert_eq!(lines.next(), Some("Part | Rack | Pieces"));
        assert!(packet.text.lines().count() > 2);
    }
    let all = cells(&book);
    assert_eq!(all.len(), 1 + 3 + 3 * 40);
    let piece = (
        "5002".to_owned(),
        Some("5,002".to_owned()),
        Some("Pieces".to_owned()),
    );
    assert_eq!(all["C6"], piece);
    assert_eq!(all["A43"].0, "Bolzen №39");
    let text = &book.packets[0].text;
    assert!(
        text.lines().any(|line| line == "Bolzen №2 | R2 | 5,002"),
        "{text}"
    );
    // Amounts are evidence, not something to search for.
    assert!(!book.packets[0].index.as_ref().unwrap().contains("5,002"));
}

#[test]
fn every_limit_keeps_every_cell() {
    let long = "The gate was opened and closed again. ".repeat(60);
    let mut rows = stock(30) + &row(40, &["Remark", "Gate"]);
    rows += &row(41, &[&long, "north"]);
    // The first row of a table is too long, and two of its columns are empty there.
    rows += &row(50, &["*Pump", "*Finding", "*Crew", "*Repair"]);
    rows += &row(51, &["P-1", &long]);
    rows += &row(52, &["P-2", "dry", "west", "none"]);
    let whole = cells(&read(&[("Stock", sheet(&rows, ""))], 4096));
    assert_eq!(whole.len(), 1 + 3 + 90 + 4 + 4 + 2 + 4);
    for size in [8, 24, 90, 500] {
        let book = read(&[("Stock", sheet(&rows, ""))], size);
        let found = cells(&book);
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            whole.keys().collect::<Vec<_>>(),
            "{size}"
        );
        let said: usize = book
            .packets
            .iter()
            .map(|p| p.text.matches("gate was opened").count())
            .sum();
        assert!(said >= if size > 8 { 120 } else { 80 }, "{said} at {size}");
    }
}

#[test]
fn units_start_with_the_names_and_point_to_their_rows() {
    let book = Loader::default()
        .workbook(
            "book.xlsx",
            package(&[("Stock", sheet(&stock(400), ""))]),
            4096,
            &words,
        )
        .unwrap();
    let packet = &book.packets[0];
    check(packet, 4096);
    assert!(packet.units.len() > 2);
    for unit in &packet.units {
        assert!(
            unit.text
                .starts_with("Stock › Warehouse Nørrebro\nPart | Rack | Pieces\n"),
            "{}",
            unit.text
        );
        let last = unit.text.lines().last().unwrap();
        assert!(last.starts_with("Bolzen №") && packet.text[unit.span.clone()].contains(last));
    }
}

#[test]
fn hidden_rows_and_columns_never_come_out() {
    let mut rows = row(1, &["Part", "Margin", "Pieces"]);
    for n in 2..9 {
        rows += &row(n, &[&format!("P{n}"), &format!("secret{n}"), "7"]);
    }
    let rows = rows.replace("<row r=\"5\">", "<row r=\"5\" hidden=\"1\">");
    let xml = sheet(&rows, "").replace(
        "<sheetData>",
        "<cols><col min=\"2\" max=\"2\" width=\"9\" hidden=\"1\"/></cols><sheetData>",
    );
    let book = read(&[("Open", xml)], 4096);
    let all = cells(&book);
    assert!(all.contains_key("A4") && !all.contains_key("A5"));
    assert!(all.keys().all(|address| !address.starts_with('B')));
    for packet in &book.packets {
        let said = format!("{packet:?}");
        assert!(!said.contains("secret") && !said.contains("Margin") && !said.contains("P5"));
    }
}

#[test]
fn tables_side_by_side_do_not_mix() {
    let mut rows = row(
        1,
        &["Crew", "Shift", "Hours", "", "", "Crane", "Place", "Tons"],
    );
    for n in 2..8 {
        let (crew, crane) = (format!("crew {n}"), format!("crane {n}"));
        rows += &row(n, &[&crew, "early", "30", "", "", &crane, "dock", "90"]);
    }
    let book = read(&[("Plan", sheet(&rows, ""))], 4096);
    assert_eq!(book.packets.len(), 1);
    let text = &book.packets[0].text;
    assert!(text.contains("\ncrew 3 | early | 30\n"), "{text}");
    assert!(text.contains("\ncrane 3 | dock | 90\n"), "{text}");
    let all = cells(&book);
    assert_eq!(all["C4"].2.as_deref(), Some("Hours"));
    assert_eq!(all["H4"].2.as_deref(), Some("Tons"));
    let ranges: Vec<_> = book.packets[0]
        .evidence
        .iter()
        .map(|e| &e["range"])
        .collect();
    assert_eq!(ranges, ["A2:C7", "F2:H7"]);
}

#[test]
fn missing_results_are_counted_and_empty_sheets_named() {
    let formula =
        "<row r=\"2\"><c r=\"A2\"><f>SUM(B1:B9)</f></c><c r=\"B2\"><f>1+1</f><v>2</v></c></row>";
    let rows = row(1, &["Total", "Two"]) + formula;
    let book = read(
        &[("Sums", sheet(&rows, "")), ("Later", sheet("", ""))],
        4096,
    );
    assert_eq!(book.lost.len(), 1);
    assert!(
        book.lost[0].starts_with("1 formula has no stored result, the first in Sums!A2."),
        "{:?}",
        book.lost
    );
    // The overview names the sheet without a value, which has no passage of its own then.
    assert!(book.packets.iter().all(|packet| packet.kind != "sheet"));
    let overview = book
        .packets
        .iter()
        .find(|packet| packet.kind == "workbook")
        .unwrap();
    assert_eq!(overview.text.lines().last(), Some("Later"));
    assert_eq!(
        overview.evidence.last().unwrap()["sheet"].as_str(),
        Some("Later")
    );
    // A workbook where Excel stored every result lacks nothing.
    let rows = row(1, &["Total"]) + "<row r=\"2\"><c r=\"A2\"><f>1+1</f><v>2</v></c></row>";
    assert!(read(&[("Sums", sheet(&rows, ""))], 4096).lost.is_empty());
}

/// The first lines of the passages of one sheet.
fn heads(book: &Workbook) -> Vec<&str> {
    let texts = book.packets.iter().map(|packet| packet.text.as_str());
    texts.map(|text| text.lines().next().unwrap()).collect()
}

#[test]
fn a_question_without_an_answer_is_no_heading() {
    let form = |mark: &str| {
        let mut rows = row(1, &["*Check", "*Result", "*By", "*Remark"]);
        for n in 0..30 {
            // Every tenth question has no answer yet.
            let question = format!("{}Pump {n} inspected", if n % 10 == 2 { mark } else { "" });
            let cells = [question.as_str(), "yes", "Kim", "no remark"];
            rows += &row(n + 2, if n % 10 == 2 { &cells[..1] } else { &cells });
        }
        read(&[("Form", sheet(&rows, ""))], 40)
    };
    let book = form("");
    assert!(book.packets.len() > 4);
    for head in heads(&book) {
        assert!(!head.contains("Pump"), "{head}");
    }
    for unit in book.packets.iter().flat_map(|packet| &packet.units) {
        assert!(!unit.text.contains("› Pump"), "{}", unit.text);
    }
    // The same line in bold stands above those after it, up to the next one.
    let book = form("*");
    let found = heads(&book);
    assert!(
        found
            .iter()
            .any(|head| head.ends_with("› Pump 2 inspected")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|head| head.ends_with("› Pump 22 inspected")),
        "{found:?}"
    );
}

#[test]
fn merged_and_outdented_lines_are_headings() {
    let mut rows = row(1, &["*Cost", "*Plan", "*Actual"]);
    for n in 0..24 {
        let name = format!("Position {n}");
        let alone = match n {
            3 => "North plant",
            13 => "South plant",
            _ => "",
        };
        rows += &match alone {
            "" => row(n + 2, &[&name, "10", "11"]),
            _ => row(n + 2, &[alone]),
        };
    }
    let merge = "<mergeCells count=\"1\"><mergeCell ref=\"A5:C5\"/></mergeCells>";
    let book = read(&[("Costs", sheet(&rows, merge))], 30);
    // The packet with the cell says how far it was merged.
    let areas = book.packets.iter().filter_map(|packet| {
        let area = packet.data.get("merged")?;
        assert!(book.cells(packet).any(|cell| cell.address == "A5"));
        Some(area.to_string())
    });
    assert_eq!(areas.collect::<Vec<_>>(), [r#"["A5:C5"]"#]);
    let found = heads(&book);
    assert!(
        found.iter().any(|head| head.ends_with("› North plant")),
        "{found:?}"
    );
    // The other one has no sign, so nothing says that it speaks about the rows below it.
    assert!(
        found.iter().all(|head| !head.ends_with("› South plant")),
        "{found:?}"
    );
}

#[test]
fn repeated_formula_evidence_uses_one_budget_across_sheets() {
    let rows = row(1, &["A", "B", "C", "D"])
        + &(2..80)
            .map(|n| row(n, &[&format!("=A$1+B$1+C$1+D$1+{n}")]))
            .collect::<String>();
    let data = sheet(&rows, "");
    let mut loader = Loader::default();
    loader.options.limits.max_output_bytes = 64 << 10;
    let book = loader
        .workbook(
            "budget.xlsx",
            package(&[("North", data.clone()), ("South", data)]),
            4096,
            &words,
        )
        .unwrap();
    assert!(
        book.lost
            .iter()
            .any(|s| s.contains("max_output_bytes") && s.contains("formula descriptions"))
    );
    let entries = |kind| {
        book.packets
            .iter()
            .filter(|p| p.kind == kind)
            .filter_map(|p| p.program.as_ref())
            .map(|p| p["formulas"].as_array().unwrap().len())
            .sum::<usize>()
    };
    assert_eq!(entries("row"), 156);
    assert!((1..156).contains(&entries("formula")));
}

#[test]
fn equal_formulas_stand_once_in_the_packet_of_their_rows() {
    let mut rows = row(1, &["*Item", "*Pieces", "*Price", "*Total", "*Share"]);
    for n in 2..30 {
        let (total, share) = (format!("=B{n}*C{n}"), format!("=D{n}/D$30"));
        rows += &row(n, &[&format!("Item {n}"), "3", "4", &total, &share]);
    }
    rows += &row(30, &["Sum", "=SUM(B2:B29)", "=SUM(C2:C29)", "=SUM(D2:D29)"]);
    let book = read(&[("Costs", sheet(&rows, ""))], 4096);
    let program = book.packets[0].program.as_ref().unwrap();
    assert_eq!(program["executed"], false);
    let said: Vec<_> = program["formulas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let place = f.get("range").unwrap_or(&f["cell"]);
            format!(
                "{} {}",
                place.as_str().unwrap(),
                f["expression"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        said,
        ["D2:D29 =B2*C2", "E2:E29 =D2/D$30", "B30:D30 =SUM(B2:B29)"]
    );
    // Each passage has the formulas of its own rows or of its own words, and a limit leaves none
    // out of either.
    for (size, category) in [12, 40, 200]
        .map(|size| [(size, "data"), (size, "program")])
        .concat()
    {
        let book = read(&[("Costs", sheet(&rows, ""))], size);
        let mut found = 0;
        for packet in book.packets.iter().filter(|p| p.category == category) {
            let formulas = packet
                .program
                .iter()
                .flat_map(|p| p["formulas"].as_array().unwrap());
            for formula in formulas {
                let place = formula.get("range").unwrap_or(&formula["cell"]);
                let (first, last) = place
                    .as_str()
                    .and_then(|place| place.split_once(':'))
                    .unwrap_or((place.as_str().unwrap(), place.as_str().unwrap()));
                let number = |cell: &str| cell[1..].parse::<usize>().unwrap();
                let column = |cell: &str| cell.as_bytes()[0] as usize;
                found += (number(last) - number(first) + 1) * (column(last) - column(first) + 1);
            }
            // SUM over 28 cells keeps the range. Only a short list of
            // values may be expanded into the sentence beside the formula.
            if packet.kind == "formula"
                && let Some(program) = &packet.program
                && let Some(total) = program["formulas"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|f| f["cell"] == "B30")
            {
                assert_eq!(program["partial"], true);
                assert_eq!(
                    packet.limitations,
                    ["Some input values or results are abbreviated. See the cited cells."]
                );
                assert_eq!(total["inputs"][0]["range"], "B2:B29");
            } else {
                assert!(
                    packet.limitations.is_empty(),
                    "{size} {category} {:?}",
                    packet.limitations
                );
            }
        }
        assert_eq!(found, 28 * 2 + 3, "{size} {category}");
    }
}

#[test]
fn a_long_title_or_column_name_stands_in_full_once() {
    let about = "The prices before 2008 were asked twice a year and do not compare. ".repeat(4);
    let name = "Price in the first half of the year with all taxes and levies ".repeat(5);
    let names = row(4, &["*Country", &format!("*{}", name.trim()), "*Note"]);
    let data = (5..90).map(|n| row(n, &[&format!("Country {n}"), "12", "estimated"]));
    let rows = row(1, &[about.trim()])
        + "<row r=\"2\"><c r=\"A2\" t=\"str\"><f>B5&amp;Z1</f><v>Prices of 2026</v></c></row>"
        + &names
        + &data.collect::<String>();
    // Whether one text has the words of another one in their order.
    let holds = |said: &[&str], whole: &str| {
        let mut said = said.iter().flat_map(|text| text.split_whitespace());
        whole.split_whitespace().all(|word| said.any(|s| s == word))
    };
    for size in [30, 90, 4096] {
        let book = read(&[("Prices", sheet(&rows, ""))], size);
        for (cell, whole) in [("A1", &about), ("B4", &name)] {
            let cites = |packet: &&Packet| {
                let mut evidence = packet.evidence.iter();
                evidence.any(|e| e["range"] == cell && e["role"] == "title")
            };
            let parts: Vec<_> = book.packets.iter().filter(cites).collect();
            let texts: Vec<_> = parts.iter().map(|packet| packet.text.as_str()).collect();
            assert!(holds(&texts, whole), "{size} {cell}: {texts:?}");
            // A search finds the end of it as well as the start.
            let units = parts.iter().flat_map(|packet| &packet.units);
            let units: Vec<_> = units.map(|unit| unit.text.as_str()).collect();
            assert!(
                units.is_empty() || holds(&units, whole),
                "{size} {cell}: {units:?}"
            );
        }
        // The formula of a title is kept as well, and it has its own passage in words.
        for category in ["data", "program"] {
            let packets = book.packets.iter().filter(|p| p.category == category);
            let formulas = packets.filter_map(|packet| packet.program.as_ref());
            let formulas = formulas.flat_map(|program| program["formulas"].as_array().unwrap());
            let cells: Vec<_> = formulas.map(|formula| &formula["cell"]).collect();
            assert_eq!(cells, ["A2"], "{size} {category}");
        }
        assert!(
            book.packets
                .iter()
                .all(|packet| words(&packet.text) <= size)
        );
    }
}

/// Counts an unbroken word as more than its parts, as a tokenizer may.
fn greedy(text: &str) -> usize {
    let words = text.split_whitespace();
    words
        .map(|word| word.len().div_ceil(6) + word.len() / 60)
        .sum()
}

#[test]
fn the_whole_text_is_counted_where_its_words_prove_nothing() {
    let long = "abcdef".repeat(700);
    let rows = row(1, &["Key", "Value", "Note"]) + &row(2, &["first", &long, "end"]);
    for size in [60, 300, 900] {
        let book = Loader::default()
            .workbook(
                "book.xlsx",
                package(&[("Keys", sheet(&rows, ""))]),
                size,
                &greedy,
            )
            .unwrap();
        let mut said = 0;
        for packet in &book.packets {
            assert!(
                greedy(&packet.text) <= size,
                "{size}: {}",
                greedy(&packet.text)
            );
            assert!(
                packet
                    .units
                    .iter()
                    .all(|unit| greedy(&unit.text) <= size.min(384))
            );
            said += packet.text.matches("abcdef").count();
        }
        assert!(said > 600, "{size}: {said}");
    }
}

const PARTS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn links(entries: &[(&str, &str)]) -> String {
    let all = entries.iter().enumerate().map(|(n, (kind, target))| {
        format!(
            "<Relationship Id=\"rId{}\" Type=\"{OFFICE}/{kind}\" Target=\"{target}\"/>",
            n + 1
        )
    });
    format!(
        "<Relationships xmlns=\"{PARTS}\">{}</Relationships>",
        all.collect::<String>()
    )
}

#[test]
fn a_broken_chart_does_not_shift_the_others() {
    const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
    const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    const PLACE: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
    let chart = |title: &str, column: char| {
        let points = |tag: &str, values: [&str; 2]| {
            let all = values.iter().enumerate();
            let all = all.map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"));
            format!(
                "<c:{tag}><c:ptCount val=\"2\"/>{}</c:{tag}>",
                all.collect::<String>()
            )
        };
        format!(
            "<c:chartSpace xmlns:c=\"{CHART}\" xmlns:a=\"{DRAW}\"><c:chart><c:title><c:tx><c:rich>\
             <a:p><a:r><a:t>{title}</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea>\
             <c:barChart><c:ser><c:idx val=\"0\"/><c:cat><c:strRef><c:f>Data!$A$2:$A$3</c:f>{}\
             </c:strRef></c:cat><c:val><c:numRef><c:f>Data!${column}$2:${column}$3</c:f>{}</c:numRef>\
             </c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>",
            points("strCache", ["north", "south"]),
            points("numCache", ["3", "4"]),
        )
    };
    let frame = |n: usize| {
        format!(
            "<xdr:twoCellAnchor><xdr:from><xdr:col>4</xdr:col><xdr:row>{0}</xdr:row></xdr:from>\
             <xdr:to><xdr:col>8</xdr:col><xdr:row>{1}</xdr:row></xdr:to><xdr:graphicFrame>\
             <xdr:nvGraphicFramePr><xdr:cNvPr id=\"{n}\" name=\"Chart {n}\"/></xdr:nvGraphicFramePr>\
             <a:graphic><a:graphicData><c:chart r:id=\"rId{n}\"/></a:graphicData></a:graphic>\
             </xdr:graphicFrame></xdr:twoCellAnchor>",
            n * 10,
            n * 10 + 8
        )
    };
    let read = |second: String| {
        let frames: String = (1..4).map(frame).collect();
        let parts = [
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                links(&[("drawing", "../drawings/drawing1.xml")]),
            ),
            (
                "xl/drawings/drawing1.xml",
                format!(
                    "<xdr:wsDr xmlns:xdr=\"{PLACE}\" xmlns:a=\"{DRAW}\" xmlns:c=\"{CHART}\" \
                     xmlns:r=\"{OFFICE}\">{frames}</xdr:wsDr>"
                ),
            ),
            (
                "xl/drawings/_rels/drawing1.xml.rels",
                links(&[
                    ("chart", "../charts/chart1.xml"),
                    ("chart", "../charts/chart2.xml"),
                    ("chart", "../charts/chart3.xml"),
                ]),
            ),
            ("xl/charts/chart1.xml", chart("Rain", 'B')),
            ("xl/charts/chart2.xml", second),
            ("xl/charts/chart3.xml", chart("Snow", 'C')),
        ];
        let data = row(1, &["Place", "Rain", "Snow"])
            + &row(2, &["north", "3", "3"])
            + &row(3, &["south", "4", "4"]);
        let bytes = with_parts(&[("Data", sheet(&data, ""))], &parts);
        let book = Loader::default()
            .workbook("book.xlsx", bytes, 4096, &words)
            .unwrap();
        let charts = book.packets.iter().filter(|packet| packet.kind == "chart");
        let said: Vec<_> = charts
            .map(|packet| {
                let values = &packet.data["chart"]["series"][0]["values"];
                (
                    packet.context[1].clone(),
                    values.as_str().unwrap().to_owned(),
                )
            })
            .collect();
        (said, book.lost)
    };
    let pair = |title: &str, column: char| {
        (
            format!("Column chart: {title}"),
            format!("Data!${column}$2:${column}$3"),
        )
    };
    let (said, lost) = read("<c:chartSpace".into());
    assert_eq!(said, [pair("Rain", 'B'), pair("Snow", 'C')]);
    assert!(
        lost.len() == 1 && lost[0].contains("chart2.xml"),
        "{lost:?}"
    );
    // With a title of its own the second one comes between them.
    let (said, lost) = read(chart("Wind", 'D'));
    assert_eq!(
        said,
        [pair("Rain", 'B'), pair("Wind", 'D'), pair("Snow", 'C')]
    );
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn a_long_tail_of_a_sheet_is_bounded_and_named() {
    let rule = "<conditionalFormatting sqref=\"A1\"/>".repeat(300_000);
    let rows = row(1, &["Part", "Pieces"]) + &row(2, &["Bolt", "5"]);
    let table = |tail: &str| {
        let sheets = [("Rules", sheet(&rows, tail)), ("Plain", sheet(&rows, ""))];
        Loader::default()
            .workbook("book.xlsx", package(&sheets), 4096, &words)
            .unwrap()
    };
    assert!(table(&rule[..rule.len() / 2]).lost.is_empty());
    let book = table(&(rule.clone() + &rule));
    assert_eq!(
        book.lost,
        ["The filters, rules and links of sheet Rules are too long to read."]
    );
    assert_eq!(cells(&book).len(), 4);

    // A part that holds more than it declares is read no further than that.
    let mut bytes = package(&[("Rules", sheet(&rows, &rule))]);
    let name = b"xl/worksheets/sheet1.xml";
    let entry = bytes
        .windows(46 + name.len())
        .position(|w| w.starts_with(b"PK\x01\x02") && w.ends_with(name))
        .unwrap();
    bytes[entry + 24..entry + 28].copy_from_slice(&64u32.to_le_bytes());
    assert!(
        Loader::default()
            .workbook("book.xlsx", bytes, 4096, &words)
            .is_err()
    );
}

/// Four times the sheet takes four times the work, whatever stands on it. What is counted is the
/// text whose length in tokens is asked for, since a clock also tells how busy the machine is.
#[test]
fn hostile_sheets_stay_fast() {
    let work = |data: String, last: &str| {
        let counted = Cell::new(0);
        let measure = |text: &str| {
            counted.set(counted.get() + text.len());
            text.len() / 4
        };
        let book = Loader::default()
            .workbook("book.xlsx", package(&[("One", data)]), 4096, &measure)
            .unwrap();
        assert!(cells(&book).contains_key(last), "{last}");
        for packet in &book.packets {
            assert!(packet.text.len() / 4 <= 4096);
        }
        counted.get()
    };
    let bounded = |name: &str, small: usize, large: usize| {
        assert!(large < 5 * small, "{name}: {small} {large}");
    };

    let unbroken = |size| work(sheet(&row(1, &[&"x".repeat(size), "end"]), ""), "B1");
    bounded(
        "a text without a break",
        unbroken(100_000),
        unbroken(400_000),
    );

    // The second table is as wide as a sheet can be.
    let wide = |size, last| {
        let names: Vec<_> = (0..size).map(|n| format!("Reading {n}")).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let numbers = vec!["12"; size];
        let rows = row(1, &names) + &row(2, &numbers) + &row(3, &numbers);
        work(sheet(&rows, ""), last)
    };
    bounded("a wide table", wide(4096, "FAN3"), wide(16_384, "XFD3"));

    let islands = |size| {
        let rows: String = (0..size).map(|n| row(3 * n + 1, &["Item", "4"])).collect();
        work(sheet(&rows, ""), &format!("A{}", 3 * size - 2))
    };
    bounded("tables of two cells", islands(2250), islands(9000));

    let merge = "<mergeCells count=\"1\"><mergeCell ref=\"A1:XFD1048576\"/></mergeCells>";
    let merged = |size| {
        let rows: String = (1..=size).map(|n| row(n, &["a", "b"])).collect();
        work(sheet(&rows, merge), "A1")
    };
    bounded("a merge over the whole sheet", merged(500), merged(2000));
}
