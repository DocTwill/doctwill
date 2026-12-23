//! Passages of a table: whole rows below their title, their column names and their labels.
use doctwill::{Document, Loader, Room, Style, passages, table_pieces};
use std::cell::Cell;

fn load(name: &str, text: &str) -> Document {
    Loader::default()
        .load_bytes(name, text.as_bytes().to_vec())
        .unwrap()
}

fn texts(doc: &Document, size: usize) -> Vec<String> {
    let all = passages(doc, size, size, 0).unwrap();
    all.into_iter().map(|p| p.text).collect()
}

/// `th` and `td` cells, with `*3` for a cell over three columns and `/2` for one over two rows.
fn html(rows: &[&[&str]]) -> String {
    let cell = |tag: &str, text: &str| {
        let (text, span) = match text.rsplit_once(['*', '/']) {
            Some((text, n)) => (text, n),
            None => (text, ""),
        };
        let name = if span.is_empty() {
            String::new()
        } else {
            let wide = rows.iter().flat_map(|r| r.iter());
            let wide = wide.into_iter().any(|c| *c == format!("{text}*{span}"));
            format!(" {}={span}", if wide { "colspan" } else { "rowspan" })
        };
        format!("<{tag}{name}>{text}</{tag}>")
    };
    let row = |(i, row): (usize, &&[&str])| {
        let tag = if i == 0 { "th" } else { "td" };
        let cells: String = row.iter().map(|text| cell(tag, text)).collect();
        format!("<tr>{cells}</tr>")
    };
    rows.iter().enumerate().map(row).collect()
}

#[test]
fn a_question_goes_with_its_answers_or_is_said_again_above_the_rest_of_them() {
    let doc = load(
        "a.html",
        &format!(
            "<table>{}</table>",
            html(&[
                &["No", "Key", "Text"],
                &["1.", "Who paints the shed?*2"],
                &["", "A", "Anna"],
                &["", "B", "Bela"],
                &["2.", "Who counts the ropes?*2"],
                &["", "A", "Carl"],
                &["", "B", "Dora"],
                &["", "C", "Emil"],
                &["", "D", "Finn"],
            ])
        ),
    );
    let names = "No | Key | Text";
    let ask = |n: usize, text: &str| format!("| {n}. | {text} | {text} |");
    let second = ask(2, "Who counts the ropes?");
    let first = ask(1, "Who paints the shed?") + "\n|  | A | Anna |\n|  | B | Bela |";
    let rest = "|  | A | Carl |\n|  | B | Dora |\n|  | C | Emil |\n|  | D | Finn |";
    // The second question has room below the first one, and its answers have not.
    let cut = passages(&doc, 135, 135, 0).unwrap();
    let texts: Vec<_> = cut.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            format!("{names}\n{first}"),
            format!("{names}\n{second}\n{rest}")
        ]
    );
    // The next passage cites the question that it took along.
    let blocks = |at: usize| cut[at].block_ids.len();
    assert_eq!((blocks(0), blocks(1)), (4, 5));
}

#[test]
fn each_passage_names_the_table_the_columns_and_the_labels_above() {
    let rows = html(&[
        &["Region", "City", "2023", "2024"],
        &["Europe*4"],
        &["North", "Oslo", "12.5", "14"],
        &["", "Bergen", "2.5", "4"],
        &["", "", "15.0", "18"],
        &["Asia*4"],
        &["East", "Osaka", "7.5", "9"],
    ]);
    let doc = load(
        "a.html",
        &format!("<table><caption>Sales by year</caption>{rows}</table>"),
    );
    let names = "Sales by year\nRegion | City | 2023 | 2024";
    assert_eq!(
        texts(&doc, 400),
        [format!(
            "{names}\n| Europe |\n| North | Oslo | 12.5 | 14 |\n|  | Bergen | 2.5 | 4 |\n\
             |  |  | 15.0 | 18 |\n| Asia |\n| East | Osaka | 7.5 | 9 |"
        )]
    );
    let cut = texts(&doc, 91);
    assert_eq!(
        cut,
        [
            format!("{names}\n| Europe |\n| North | Oslo | 12.5 | 14 |"),
            // The row leaves out both labels that stand above it. An empty cell tells the second
            // one from a title as wide as the table.
            format!("{names}\n| Europe |\n| North |  |\n|  | Bergen | 2.5 | 4 |"),
            // A sum without a label belongs to no city. The next title goes with its rows.
            format!("{names}\n| Europe |\n|  |  | 15.0 | 18 |"),
            format!("{names}\n| Asia |\n| East | Osaka | 7.5 | 9 |"),
        ]
    );
    let all = passages(&doc, 91, 91, 0).unwrap();
    // The caption is cited once, and no passage holds it alone. Repeated lines are not cited.
    let blocks: Vec<Vec<&str>> = (all.iter())
        .map(|p| {
            p.block_ids
                .iter()
                .map(|id| id.rsplit_once(":b").unwrap().1)
                .collect()
        })
        .collect();
    assert_eq!(
        blocks,
        [
            vec!["1", "2", "3", "4"],
            vec!["5"],
            vec!["6"],
            vec!["7", "8"]
        ]
    );
    assert_eq!(
        all[1].index_text,
        "Sales by year\nRegion  City  2023  2024\nEurope\nNorth\nBergen"
    );
}

#[test]
fn a_title_in_a_table_of_its_own_is_shown_with_the_rows() {
    let book = "Costs of pumps,,\n,,\nItem,Unit,EUR\nPump,m,5\nValve,kg,7\n";
    for (size, count) in [(400, 1), (60, 2)] {
        let doc = load("a.csv", book);
        let all = texts(&doc, size);
        assert_eq!(all.len(), count, "{all:?}");
        for text in &all {
            assert!(text.starts_with("| Costs of pumps") || text.starts_with("Costs of pumps\n"));
            assert!(text.contains("Item | Unit | EUR"), "{text}");
        }
    }
}

#[test]
fn several_cells_above_the_names_keep_their_places() {
    let rows = html(&[
        &["Plan", "", "2025", ""],
        &["Item", "Unit", "First half", "Second half"],
        &["Pump", "m", "5.5", "6.5"],
        &["Valve", "kg", "7.5", "8.5"],
    ]);
    // The file calls only the second row a header.
    let rows = rows
        .replacen("<th>", "<td>", 4)
        .replacen("</th>", "</td>", 4);
    let book = "Plan,,2025,\nItem,Unit,First half,Second half\nPump,m,5.5,6.5\nValve,kg,7.5,8.5\n";
    for doc in [
        load("a.html", &format!("<table>{rows}</table>")),
        load("a.csv", book),
    ] {
        let all = texts(&doc, 400);
        assert_eq!(all.len(), 1);
        assert!(all[0].starts_with("| Plan |  | 2025 |  |\n"), "{}", all[0]);
        let cut = texts(&doc, 90);
        assert!(cut.len() > 1);
        assert!(cut[0].starts_with("| Plan |  | 2025 |"), "{}", cut[0]);
        assert!(
            cut[1].contains("Item | Unit | First half | Second half"),
            "{}",
            cut[1]
        );
    }
}

#[test]
fn a_name_that_is_too_long_to_repeat_stands_once_below_the_titles() {
    let long = "what was measured at the site in the second half of the year ".repeat(3);
    let long = long.trim();
    let rows = html(&[
        &["Report of pumps*3"],
        &["Extract of August*3"],
        &["Item", "Unit\nof it", long],
        &["Pump", "m", "5.5"],
        &["Valve", "kg", "7.5"],
    ]);
    // The file calls only the third row a header.
    let (titles, names) = rows.split_once("<tr><td>Item").unwrap();
    let names = format!("<tr><th>Item{names}").replacen("</td><td>", "</th><th>", 2);
    let rows = titles.replace("th", "td") + &names.replacen("</td></tr>", "</th></tr>", 1);
    let book = format!(
        "Report of pumps,,\nExtract of August,,\nItem,\"Unit\nof it\",{long}\nPump,m,5.5\nValve,kg,7.5\n"
    );
    for doc in [
        load("a.html", &format!("<table>{rows}</table>")),
        load("a.csv", &book),
    ] {
        assert_eq!(doc.tables[0].header_rows, [3]);
        for (size, count) in [(1000, 1), (450, 1), (270, 2)] {
            let all = texts(&doc, size);
            assert_eq!(all.len(), count, "{size}: {all:?}");
            for text in &all {
                assert_eq!(text.matches("Report of pumps").count(), 1, "{text}");
                assert_eq!(text.matches("Extract of August").count(), 1, "{text}");
                assert_eq!(text.matches("Item |").count(), 1, "{text}");
            }
            assert!(all[0].contains(long), "{}", all[0]);
        }
    }
    // A name of two lines is not too long.
    let rows = rows.replace(long, "Output");
    let all = texts(&load("a.html", &format!("<table>{rows}</table>")), 400);
    let title = "Report of pumps › Extract of August";
    assert_eq!(
        all,
        [format!(
            "{title}\nItem | Unit of it | Output\n| Pump | m | 5.5 |\n| Valve | kg | 7.5 |"
        )]
    );
}

#[test]
fn columns_that_do_not_fit_go_into_passages_of_their_own() {
    let mut book = String::from("No,Name");
    for c in 0..40 {
        book += &format!(",Measure number {c}");
    }
    for r in 0..30 {
        book += &format!("\n{},Site {r}", 100 + r);
        for c in 0..40 {
            book += &format!(
                ",{}",
                if c == 7 {
                    String::new()
                } else {
                    format!("{r}.{c}")
                }
            );
        }
    }
    let all = texts(&load("a.csv", &book), 600);
    let mut seen = 0;
    for text in &all {
        assert!(text.chars().count() <= 600);
        let (names, rows) = text.split_once('\n').unwrap();
        let names: Vec<_> = names.split(" | ").collect();
        assert_eq!(names[..2], ["No", "Name"]);
        for row in rows.lines() {
            let cells: Vec<_> = row
                .trim_matches(['|', ' '])
                .split('|')
                .map(str::trim)
                .collect();
            let r: usize = cells[0].parse().unwrap();
            assert_eq!(cells[1], format!("Site {}", r - 100));
            for (name, cell) in names[2..].iter().zip(&cells[2..]) {
                let c = name.strip_prefix("Measure number ").unwrap();
                assert!(
                    cell.is_empty() || *cell == format!("{}.{c}", r - 100),
                    "{text}"
                );
                seen += usize::from(!cell.is_empty());
            }
        }
    }
    assert_eq!(seen, 30 * 39);
}

#[test]
fn a_group_of_columns_repeats_what_tells_the_rows_apart() {
    // The same operator, type and number come again. Only the field makes a row.
    let mut book = String::from("Operator,Type,No,Field,Remark");
    (0..30).for_each(|c| book += &format!(",Production in period {c}"));
    for r in 0..12 {
        book += &format!("\nBeach,PL,{},Field {r},none", r / 4);
        (0..30).for_each(|c| book += &format!(",{r}.{c}"));
    }
    let all = texts(&load("a.csv", &book), 700);
    assert!(all.len() > 4);
    for text in &all {
        assert!(
            text.starts_with("Operator | Type | No | Field | "),
            "{text}"
        );
        assert!(
            text.lines()
                .skip(1)
                .all(|row| row.starts_with("| Beach | PL | "))
        );
    }
    // Where the first column tells them apart, its name follows and nothing else.
    let book = book
        .replace("Operator,Type", "Key,Type")
        .replace("\nBeach", "\nB-");
    let mut n = 0;
    let book: String = (book.split("B-"))
        .map(|part| {
            n += 1;
            format!(
                "{part}{}",
                if n > 12 {
                    String::new()
                } else {
                    format!("B-{n}")
                }
            )
        })
        .collect();
    let all = texts(&load("a.csv", &book), 700);
    let later = all.iter().find(|text| text.contains("period 20")).unwrap();
    assert!(later.starts_with("Key | Type | Production"), "{later}");
}

#[test]
fn a_merged_cell_is_in_each_row_that_it_reaches() {
    let long = "A long remark about the pump and its parts. ".repeat(4);
    let rows = html(&[
        &["Item", "EUR", "Remark"],
        &["Pump/3", "5.5", &format!("{long}/3")],
        &["6.5"],
        &["7.5"],
        &["Note below the table*3"],
    ]);
    let all = texts(&load("a.html", &format!("<table>{rows}</table>")), 400);
    let text = all.join("\n");
    assert_eq!(text.matches("| Pump |").count(), 3);
    assert_eq!(text.matches("A long remark").count(), 4);
    // A row that only goes on with cells from above is not written again.
    let tall = "<table><tr><th>a</th><th>b</th></tr><tr><td>c</td><td>d</td></tr>\
                <tr><td colspan=2 rowspan=3>Source: survey</td></tr><tr></tr><tr></tr></table>";
    let all = texts(&load("a.html", tall), 400).join("\n");
    assert_eq!(all.matches("Source: survey").count(), 1, "{all}");
}

#[test]
fn a_table_without_names_keeps_its_rows() {
    let doc = load("a.csv", "12,15\n13,17\n14,19\n");
    let all = passages(&doc, 400, 400, 0).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0].text,
        "| 12 | 15 |\n| --- | --- |\n| 13 | 17 |\n| 14 | 19 |"
    );
    assert_eq!(all[0].index_text, "12\n13\n14");
    let merged = "<table><tr><td>12</td><td rowspan=2>15</td></tr><tr><td>13</td></tr>\
                  <tr><td colspan=2>14</td></tr></table>";
    let all = texts(&load("a.html", merged), 400);
    assert_eq!(all, ["| 12 | 15 |\n| 13 | 15 |\n| 14 |"]);
}

#[test]
fn a_small_table_needs_no_measure_and_is_cut_the_same() {
    let mut seed = 7u64;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(11);
        (seed >> 33) as usize % n
    };
    let words = ["", "7", "1,250", "Net", "月", "合計", "🦀🦀", "A longer"];
    let mut idle = 0;
    for _ in 0..600 {
        let (columns, rows) = (1 + next(40), 2 + next(6));
        let cells = (0..columns * rows).map(|i| {
            let end = if (i + 1) % columns == 0 { "\n" } else { "\t" };
            words[next(words.len())].to_owned() + end
        });
        let text: String = cells.collect();
        let doc = load("a.tsv", &text);
        let (size, rule, unit) = (40 + next(9000), next(2) == 0, 100 * next(9));
        let calls = Cell::new(0);
        // A token has three bytes or so.
        let measure = |text: &str| {
            calls.set(calls.get() + 1);
            text.len().div_ceil(3)
        };
        let cut = |bytes| {
            let room = Room {
                size,
                measure: &measure,
                bytes,
            };
            let style = Style {
                lead: "Plan",
                rule,
                unit,
                ..Style::default()
            };
            let all = (0..doc.tables.len()).map(|at| table_pieces(&doc, at, &room, style).unwrap());
            let all = all.flatten().map(|p| (p.text, p.index, p.blocks));
            all.collect::<Vec<_>>()
        };
        let measured = cut(false);
        assert!(calls.replace(0) > 0 || measured.is_empty());
        assert_eq!(cut(true), measured, "{size} {rule} {text}");
        idle += usize::from(calls.get() == 0);
    }
    assert!((100..500).contains(&idle), "{idle}");
}

/// Passages that a search reads in parts give the columns of a wide table in groups: each has the
/// labels of the rows, and names that leave half of a part to the rows.
#[test]
fn a_wide_table_stands_in_groups_of_columns() {
    let kinds = ["Weight", "Volume", "Load"];
    let name = |c: usize| match c {
        0 => "Yard".to_owned(),
        1 => "Goods".to_owned(),
        c => format!("{} of unit {c}", kinds[c % 3]),
    };
    let mut book = (0..42).map(name).collect::<Vec<_>>().join(",");
    for r in 0..30 {
        book += &format!("\nYard {},{}", r / 3, ["Steel", "Glass", "Wool"][r % 3]);
        (2..42).for_each(|c| book += &format!(",{}", 1000 + 100 * r + c));
    }
    let doc = load("a.csv", &book);
    let measure = |text: &str| text.len().div_ceil(3);
    let (unit, all) = (240, 42);
    for (size, whole) in [(4000, true), (1500, true), (500, false), (200, false)] {
        let room = Room {
            size,
            measure: &measure,
            bytes: true,
        };
        let style = Style {
            rule: true,
            unit,
            ..Style::default()
        };
        let pieces = table_pieces(&doc, 0, &room, style).unwrap();
        let mut shown = vec![0; 30 * all];
        for piece in &pieces {
            assert!(measure(&piece.text) <= size, "{size}: {}", piece.text);
            let mut here = vec![0; 30];
            for part in piece.text.split("\n\n") {
                let mut lines = part.lines().map(|line| {
                    let cells = line.trim_matches('|').split('|').map(str::trim);
                    cells.map(str::to_owned).collect::<Vec<_>>()
                });
                let names = lines.next().unwrap();
                assert!(
                    measure(&names.join(" | ")) <= unit.min(size) / 2,
                    "{names:?}"
                );
                assert!(names.len() > 2 && names[0] == "Yard" && names[1] == "Goods");
                assert!(lines.next().unwrap().iter().all(|cell| cell == "---"));
                for row in lines {
                    let value = |c: usize| row[c].parse::<usize>().unwrap() - 1000;
                    let r = value(2) / 100;
                    assert_eq!(row[0], format!("Yard {}", r / 3));
                    for c in 2..row.len() {
                        assert_eq!((value(c) / 100, &names[c]), (r, &name(value(c) % 100)));
                        shown[r * all + value(c) % 100] += 1;
                        here[r] += 1;
                    }
                }
            }
            assert!(
                !whole || here.iter().all(|count| [0, 40].contains(count)),
                "{here:?}"
            );
        }
        assert!(
            (0..30 * all).all(|at| shown[at] == usize::from(at % all > 1)),
            "{size}"
        );
    }
}

/// Long texts in few columns: what each row says stays together where its label is that of others too.
#[test]
fn rows_with_one_label_stay_whole() {
    let mut book = "Fund,Who can ask for it and until when,What it pays,Where to ask".to_owned();
    for r in 0..6 {
        let who =
            format!("Yards of group {r} on the river that were closed in month {r} ").repeat(2);
        let pays = format!("Up to {r} crowns for each day without work in the yard ").repeat(3);
        book += &format!("\nHelp for yards,{who},{pays},the office of the harbour");
    }
    let doc = load("a.csv", &book);
    let measure = |text: &str| text.len().div_ceil(3);
    for unit in [0, 160] {
        let room = Room {
            size: 240,
            measure: &measure,
            bytes: true,
        };
        let style = Style {
            rule: true,
            unit,
            ..Style::default()
        };
        let pieces = table_pieces(&doc, 0, &room, style).unwrap();
        for r in 0..6 {
            let who = format!("group {r}");
            let pays = format!("{r} crowns");
            let lines = || pieces.iter().flat_map(|piece| piece.text.lines());
            assert!(lines().any(|line| line.contains(&who) && line.contains(&pays)));
        }
    }
}

/// Every size holds, and no word of the table gets lost.
#[test]
fn any_size_shows_the_whole_table() {
    let long = "seven words that do not fit here ".repeat(5);
    let rows = html(&[
        &["Report of the year*4"],
        &["Region/2", "Sales in both years*2", "Remark/2"],
        &["2023", "2024"],
        &["Europe*4"],
        &["North | West", "1,200.50", "14", &long],
        &[
            "Sorte & Maß/2",
            "2.5",
            "4",
            "台北市信義區的地址很長沒有空格".repeat(8).as_str(),
        ],
        &["15.0", "18", "final"],
    ]);
    let html =
        format!("<p>Intro</p><table><caption>Caption text</caption>{rows}</table><p>End</p>");
    let csv =
        format!("Title of it\n\nKey,Name,Remark\n4711,Pump,{long}\n4712,Valve,{long}\n,,9.5\n");
    // The title fits beside no row, and the last column has a name only.
    let full = format!(
        "Report of pumps,,\nKey,Remark,Zone\nA1,{0},\nB2,{0},\n",
        "note of it ".repeat(20).trim()
    );
    let letters = |text: &str| -> Vec<char> {
        let mut letters: Vec<_> = text.chars().filter(|c| c.is_alphanumeric()).collect();
        letters.sort_unstable();
        letters.dedup();
        letters
    };
    for (name, text) in [("a.html", &html), ("a.csv", &csv), ("a.csv", &full)] {
        let doc = load(name, text);
        // A passage holds the text of the file, not the references that the Markdown needs.
        let content = doc.content.replace("&amp;", "&");
        let tags = content.split('<');
        let plain: Vec<_> = tags.map(|part| part.rsplit('>').next().unwrap()).collect();
        let plain = plain.join(" ");
        for size in (1..=300).chain([1000, 5000]) {
            let all = passages(&doc, size, size, 0).unwrap();
            for p in &all {
                assert!(p.text.chars().count() <= size, "{size}: {}", p.text);
                assert!(p.index_text.chars().count() <= size);
                assert!(size < 40 || !p.text.trim().is_empty());
                assert!(!p.block_ids.is_empty());
            }
            let shown: Vec<_> = all.iter().map(|p| p.text.as_str()).collect();
            let shown = shown.join("\n");
            assert_eq!(letters(&shown), letters(&plain), "{size}");
            let words = plain.split(|c: char| !c.is_alphanumeric());
            for word in words.filter(|word| size >= 60 && word.len() < 20) {
                assert!(shown.contains(word), "{size}: {word}");
            }
        }
    }
}

#[test]
fn hostile_tables_take_bounded_time_and_room() {
    // A cell of a megabyte in small passages.
    let cell = "word ".repeat(1 << 18);
    for (name, text) in [
        ("a.csv", format!("id,note\n1,{cell}\n2,{cell}\n")),
        (
            "a.html",
            html(&[&["id", "note"], &["1/2", &cell], &[&cell]]),
        ),
    ] {
        let text = match name {
            "a.html" => format!("<table>{text}</table>"),
            _ => text,
        };
        let all = texts(&load(name, &text), 60);
        assert!(all.len() > 30_000);
        assert!(all.iter().map(String::len).sum::<usize>() < 8 << 20);
    }
    // Long names over thousands of columns, below them a label of 5,000 characters in each row.
    let names: Vec<_> = (0..3000)
        .map(|c| format!("{c} {}", "name ".repeat(24)))
        .collect();
    let mut book = names.join(",");
    for r in 0..40 {
        let label = format!("\n{r} {}", "label ".repeat(if r > 20 { 900 } else { 4 }));
        book += &(label + &",7.5".repeat(2999));
    }
    let doc = load("a.csv", &book);
    let size: usize = texts(&doc, 1000).iter().map(String::len).sum();
    assert!(size < (5 * doc.content.len()) + (64 << 20), "{size}");
    // Many rows, each with nothing but a label.
    let doc = load("a.csv", &("a,b\n".to_owned() + &"label,\n".repeat(50_000)));
    assert!(
        texts(&doc, 200)
            .iter()
            .all(|text| text.starts_with("a | b") || text.starts_with("| a"))
    );
}

/// The caller of a table that goes on over pages knows its caption, which can stand below it, and the
/// names of its columns.
#[test]
fn a_caller_can_give_the_caption_and_the_names() {
    let first = "<tr><th>Depot</th><th>Coal<br>(t)</th></tr><tr><td>Aldby</td><td>17</td></tr>";
    let later: String = (1..=90)
        .map(|n| format!("<tr><td>Depot {n}</td><td>{n}5</td></tr>"))
        .collect();
    let long = "Coal in the depots, counted by hand ".repeat(6);
    let caption = long.trim();
    let page = format!("<table>{first}</table><p>.</p><table>{later}</table><p>{caption}</p>");
    let doc = load("a.html", &page);
    let below = doc.tables[1].end_block;
    assert_eq!(doc.plain_text(below).unwrap(), caption);
    let measure = str::len;
    let room = Room {
        size: 900,
        measure: &measure,
        bytes: true,
    };
    let style = Style {
        lead: "Yards",
        rule: true,
        unit: 0,
        lines: true,
        caption: &[below],
        names: Some(&doc.tables[0].headers),
        ..Style::default()
    };
    let pieces = table_pieces(&doc, 1, &room, style).unwrap();
    assert!(pieces.len() > 1);
    let names = "| Depot | Coal (t) |\n| --- | --- |\n";
    for (n, piece) in pieces.iter().enumerate() {
        // One passage gives the whole of a long caption and cites it, the others its start.
        let shown = if n == 0 {
            caption
        } else {
            piece.text.lines().nth(1).unwrap()
        };
        assert!(caption.starts_with(shown.trim_end_matches('…')));
        let first: Vec<_> = piece.text.splitn(5, '\n').take(4).collect();
        assert_eq!(first.join("\n") + "\n", format!("Yards\n{shown}\n{names}"));
        assert_eq!(piece.blocks.contains(&below), n == 0);
        assert!(piece.text.len() <= 900);
    }
    let text: String = pieces.iter().map(|p| p.text.as_str()).collect();
    assert!((1..=90).all(|n| text.matches(&format!("| Depot {n} |")).count() == 1));
}
