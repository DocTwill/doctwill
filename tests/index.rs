//! Text for an encoder: layout marks go, everything that carries meaning stays.
use doctwill::{Document, Loader, Passage, index_rows, index_text, passages};
use std::borrow::Cow;

fn load(name: &str, text: &str) -> Document {
    Loader::default()
        .load_bytes(name, text.as_bytes().to_vec())
        .unwrap()
}

fn passage<'a, 'b>(all: &'b [Passage<'a>], text: &str) -> &'b Passage<'a> {
    all.iter().find(|p| p.text.contains(text)).unwrap()
}

#[test]
fn table_rows_become_their_cells() {
    for (text, expected) in [
        (
            "| Part | Load |\n| --- | ---: |\n| A-12/3 | -5 °C |",
            "Part  Load\nA-12/3  -5 °C",
        ),
        // Empty cells and empty rows say nothing.
        (
            "| a |  | b |\n| --- | --- | --- |\n|  |  |  |\n|  | c |  |",
            "a  b\nc",
        ),
        // A title in one cell above the header, and text around the table.
        (
            "Intro\n\n| Costs |\n| Item | Due |\n| --- | --- |\n| Rent | May |\n\nEnd",
            "Intro\n\nCosts\nItem  Due\nRent  May\n\nEnd",
        ),
        // Markdown written by hand can leave out the outer pipes or the spaces.
        ("a|b\n---|---\nc|d", "a  b\nc  d"),
        // Two framed cells are a row even where the header lies in another passage.
        ("| 2024 | Rent |", "2024  Rent"),
        // The escapes belong to the table, not to the value.
        (
            r"| C:\\tmp | a \| b | 5 &lt; 6 &amp; 7 | one<br>two |",
            r"C:\tmp  a | b  5 < 6 & 7  one two",
        ),
        (
            r"| R&D | p < 0.05 | a > b | &lt;b> | &amp;copy |",
            "R&D  p < 0.05  a > b  <b>  &copy",
        ),
        ("| **Total** | `a \\| b` |", "Total  `a \\| b`"),
    ] {
        assert_eq!(index_text(text), expected, "{text}");
    }
}

/// They tell rows apart and not what a table is about.
#[test]
fn rows_of_a_markdown_file_can_have_bars_without_spaces() {
    let tail = "\ncat a.log|sort|uniq -c\nEnd";
    for (table, expected) in [
        (
            "| Part | Steel |\n|---|---|\n|Seal|grade 4|\n|Shaft|grade 5|",
            "Part  Steel\nSeal  grade 4\nShaft  grade 5",
        ),
        (
            "Part|Steel\n---|---\nSeal|grade 4",
            "Part  Steel\nSeal  grade 4",
        ),
    ] {
        assert_eq!(index_rows(table), expected);
        // The table ends at the empty line.
        assert_eq!(
            index_rows(&format!("{table}\n{tail}")),
            format!("{expected}{tail}")
        );
    }
}

#[test]
fn amounts_in_the_cells_of_a_table_are_left_out() {
    for (text, expected) in [
        (
            "| Region | Units | Share |\n| --- | --- | --- |\n| North | 1,234 | 5.2 % |\n\
             | South | -7 | (12.50) |\n| Total | $ 1 227 | - |",
            "Region  Units  Share\nNorth\nSouth\nTotal",
        ),
        // Years, dates and codes are no amounts, nor is a number with its unit.
        (
            "| Part | Since | Due | Load |\n| --- | --- | --- | --- |\n\
             | 007 | 2019 | 2024-05-01 | 5 kg |\n| 1.2.1 | 1998 | 1/6/24 | 6 kg |",
            "Part  Since  Due  Load\n007  2019  2024-05-01  5 kg\n1.2.1  1998  1/6/24  6 kg",
        ),
        // A whole number that opens a row can be its key. It opens none after an empty cell.
        (
            "| No. | Item | EUR |\n| --- | --- | --- |\n| 4711 | Pump | 12 |\n|  | 4712 | 13 |\n\
             | 1.5 | Valve | 14 |",
            "No.  Item  EUR\n4711  Pump\nValve",
        ),
        // Nothing tells the number of an account from an amount. The text still has it.
        (
            "| Item | Account | Units |\n| --- | --- | --- |\n| Pump | 306194 | 12345 |\n\
             | Valve | 306201 | 678 |",
            "Item  Account  Units\nPump\nValve",
        ),
        // The names of the columns stay, and a table without any word stays as it is.
        (
            "| mg | 0.5 | 10 |\n| --- | --- | --- |\n| Pain | 3 | 4 |",
            "mg  0.5  10\nPain",
        ),
        ("|  | 1.5 | 2 |\n|  | 3.5 | 4 |", "1.5  2\n3.5  4"),
        // The rows of a merged table.
        (
            "<table>\n<tr><th>Year</th><th colspan=\"2\">5</th></tr>\n\
             <tr><td>12</td><td>7</td><td>Net</td></tr>\n<tr><td></td><td>8</td><td>9</td></tr>\n</table>",
            "Year  5\n12  Net\n8",
        ),
        // Everywhere else a number is a word like any other.
        ("**Load** 5 | 7 and 1,234", "Load 5 | 7 and 1,234"),
    ] {
        assert_eq!(index_text(text), expected, "{text}");
    }
    assert_eq!(index_rows("0 | - | -1 | Net | 5"), "0  Net");
}

#[test]
fn a_cut_row_is_completed_only_next_to_another_row() {
    assert_eq!(
        index_text("ump | 5 m |\n| Valve | 6 m |\n| Se"),
        "ump  5 m\nValve  6 m\nSe"
    );
    assert_eq!(
        index_text("ump | 5 m |\n| Valve | 6 m"),
        "ump  5 m\nValve  6 m"
    );
    // A magnitude above a table is not its title.
    assert_eq!(index_text("|x|\n| a | b |\n| c | d |"), "|x|\na  b\nc  d");
    // Nothing shows that these lines belong to a table.
    for text in ["ump | 5 |", "ump | 5 | 6", "ump | 5 |\nnext | line"] {
        assert!(matches!(index_text(text), Cow::Borrowed(same) if same == text));
    }
    // Here the caller knows that they do. A title and an address above them are prose.
    assert_eq!(
        index_rows("Costs for P(A|B)\nump | 5 m |\n| Valve | 6 m"),
        "Costs for P(A|B)\nump  5 m\nValve  6 m"
    );
    assert_eq!(index_rows("Costs\nthe middle of &lt;one&gt; cell"), {
        "Costs\nthe middle of <one> cell"
    });
    assert_eq!(index_rows("0 | a | -1 m | "), "0  a  -1 m");
    // A title alone would answer for a table without any value.
    assert_eq!(index_rows("Costs\n|  |  |\n|  |"), "Costs\n|  |  |\n|  |");
}

#[test]
fn rows_of_merged_tables_become_their_cells() {
    let table = "<table>\n<tr><th rowspan=\"2\">Item</th><th colspan=\"2\">A &amp; B</th></tr>\n\
                 <tr><td>1 &lt; 2</td><td></td></tr>\n</table>\n<!-- Merged: R1C1:R2C1 -->";
    assert_eq!(index_text(table), "Item  A & B\n1 < 2");
    let bare = "<tr><td>1 < 2 & 3 > 2</td><td><</td><td>&lt;b> <<br>&lt;/td></td></tr>";
    assert_eq!(index_text(bare), "1 < 2 & 3 > 2  <  <b> < </td>");
    // Both ends can be cut, also inside a tag.
    for (cut, rest) in [
        (
            "wspan=\"2\">Item</td><td>B</td></tr>\n<tr><td>C</td><td cols",
            "Item  B\nC",
        ),
        ("d>Item</td><td>B</td></tr>\n<tr><td>C</td><", "Item  B\nC"),
        (
            "and y > 3</td><td>B</td></tr>\n<tr><td>x < 5",
            "and y > 3  B\nx < 5",
        ),
    ] {
        assert_eq!(index_text(cut), rest);
    }
    for foreign in [
        "<td>loose</td>",
        "<tr><td class=\"x\">a</td></tr>",
        "<tr><td><b>a</b></td></tr>",
        "x <table y",
        "<p>a</p>\n<div>b</div>",
    ] {
        assert_eq!(index_text(foreign), foreign);
    }
}

#[test]
fn strong_marks_go_only_where_they_are_emphasis() {
    for (text, expected) in [
        (
            "**Total** 12, **-5 °C** and (**a**).",
            "Total 12, -5 °C and (a).",
        ),
        ("***Note:*** use **C++**", "Note: use C++"),
        ("*one, **two*** three", "*one, two* three"),
        ("***one,** two* three", "*one, two* three"),
        (
            "The **Gender  \nAppraisal** of",
            "The Gender  \nAppraisal of",
        ),
        ("共**十二**個，**總計**：12", "共十二個，總計：12"),
        ("**kw: `**kwargs`** and **x**", "kw: `**kwargs` and x"),
        (
            "The **`<meta>`** tag, **a `b` c `d`**",
            "The `<meta>` tag, a `b` c `d`",
        ),
        ("***`a`,** b* and *c, **`d`***", "*`a`, b* and *c, `d`*"),
        ("**a `b` **c** and `**`", "**a `b` c and `**`"),
        // Backticks that nothing closes open no code.
        ("об`єктів» **142** грн.", "об`єктів» 142 грн."),
        ("**O`ahu** and **Maui**", "O`ahu and Maui"),
        ("Prize ` **100/-** and `` **5**", "Prize ` 100/- and `` 5"),
    ] {
        assert_eq!(index_text(text), expected, "{text}");
    }
}

/// A line of a cell ends at its `<br>`, beside marks and code as anywhere else.
#[test]
fn marks_beside_a_line_break_join_no_words() {
    for (cell, expected) in [
        ("one<br>**two**", "one two"),
        ("**one**<br>two", "one two"),
        ("**one**<br>**two**<br>", "one two"),
        ("**one<br>**", "one"),
        ("<br>**one<br><br> two**", "one two"),
        ("one<br>`two`<br>three", "one `two` three"),
        ("**one<br>`two`**<br>three", "one `two` three"),
        ("one &amp;<br>**two**", "one & two"),
        ("Oahu`<br>**two** &amp; x\\|y", "Oahu` two & x|y"),
        (
            "*one*<br>**10<sup>3</sup>**<br>m<sup>2</sup>",
            "*one* 10^3 m2",
        ),
    ] {
        let row = format!("| {cell} | c |");
        assert_eq!(index_rows(&row), format!("{expected}  c"), "{row}");
        let row = format!("<tr><td>{}</td><td>c</td></tr>", cell.replace("\\|", "|"));
        assert_eq!(index_text(&row), format!("{expected}  c"), "{row}");
    }
}

/// `103` for 10³ is another number, and nobody looks for `m<sup>2</sup>`.
#[test]
fn raised_and_lowered_text_stands_as_people_type_it() {
    for (text, expected) in [
        (
            "10<sup>3</sup> m<sup>2</sup> of **H<sub>2</sub>O**, see note<sup>4</sup>",
            "10^3 m2 of H2O, see note^4",
        ),
        (
            "| Area, m<sup>2</sup> | CO<sub>2</sub> |\n| --- | --- |\n| Hall<sup>a</sup> | 10<sup>-6</sup> |",
            "Area, m2  CO2\nHall^a  10^-6",
        ),
        (
            "<tr><td>x<sub>i</sub> &lt; 5</td><td colspan=\"2\">R<sup>2</sup></td></tr>",
            "xi < 5  R2",
        ),
        // The mark of a note does not make a word of an amount. A power is one.
        (
            "| Item | EUR | Germs |\n| --- | --- | --- |\n| Net | 1,234<sup>2</sup> | 10<sup>3</sup> |",
            "Item  EUR  Germs\nNet  10^3",
        ),
        // In code a tag is text.
        (
            "`<sup>` raises, as in 10<sup>3</sup>, `a<sup>b</sup>`",
            "`<sup>` raises, as in 10^3, `a<sup>b</sup>`",
        ),
        // Backticks that never close open none.
        ("O`ahu, 1837<sup>9</sup> m<sup>2</sup>", "O`ahu, 1837^9 m2"),
        ("1<sup>`2</sup>, 3", "1^`2, 3"),
        (
            "2011`/12<sup>p</sup>, ``a<sup>b</sup>`` and 10<sup>3</sup>```",
            "2011`/12^p, ``a<sup>b</sup>`` and 10^3```",
        ),
        ("x<sup>2 and 5<sub>", "x<sup>2 and 5<sub>"),
        (
            "x<sup>2</sup> ≠ x<sup>3</sup> in ``x<sub>2</sub>",
            "x2 ≠ x3 in ``x2",
        ),
    ] {
        assert_eq!(index_text(text), expected, "{text}");
        // The characters of Unicode say the same, but in code they are text like the tags.
        let mut typed = text.to_owned();
        for (tag, character) in [
            ("<sup>2</sup>", "²"),
            ("<sup>3</sup>", "³"),
            ("<sup>4</sup>", "⁴"),
            ("<sup>9</sup>", "⁹"),
            ("<sup>-6</sup>", "⁻⁶"),
            ("<sub>2</sub>", "₂"),
        ] {
            typed = typed.replace(tag, character);
        }
        assert_eq!(index_text(&typed), expected, "{typed}");
    }
    assert_eq!(
        index_text("`x²` is x²\n\n```\ny = x²\n```\nCO₂"),
        "`x²` is x2\n\n```\ny = x²\n```\nCO2"
    );
}

#[test]
fn syntax_that_only_looks_like_layout_is_returned_unchanged() {
    for text in [
        "",
        "plain text",
        // Shell, programs, patterns and grammars.
        "cat a.log | grep -v '^#' | sort | uniq -c",
        "ps aux |\n  grep python |\n  xargs kill",
        "if (a || b) { return x | y; }",
        "type Shape = Circle | Square",
        "^(GET|POST|PUT)$",
        "expr ::= term | expr '+' term",
        "2**3**4 == 2**(3**4)",
        "x = a**b * c**d",
        "f(x)**2 + g(x)**2",
        "src/**/test/**/*.py",
        "/** @param x **/",
        "int **p, **q;",
        "int **p,  \nint **q;",
        // Mathematics and significance marks.
        "|x| + |y| >= |x + y|",
        "P(A | B) = P(B | A) P(A) / P(B)",
        "{ x | x > 0 }",
        "| x | + | y |",
        "|a|b|",
        "0.45*** 0.12** 0.08*",
        "** p < 0.01, *** p < 0.001",
        "Revenue** 5 and Cost** 6",
        // Data and logs.
        "{\"a\": \"x | y\", \"b\": [1, -2]}",
        "2024-01-02T03:04:05Z | INFO | 10.0.0.1 | GET /a?b=1|2",
        "Issue | date | Page 12",
        "me@example.org | https://example.org/a_b?c=1 | v1.2.3-rc.1",
        "---",
        "****",
        // A table without any value keeps its passage from being empty.
        "| --- | --- |",
        "|  |  |",
        // Unclosed marks.
        "**open",
        "`**a | b",
    ] {
        assert!(
            matches!(index_text(text), Cow::Borrowed(same) if same == text),
            "{text}"
        );
    }
}

#[test]
fn fenced_code_is_never_edited() {
    for text in [
        "```\n| a | b |\n| --- | --- |\n```",
        "~~~sh\na | b | c\n**d** |\n~~~",
        // The passage ends inside the code, or begins inside it.
        "```sql\n| a | b |\n| c | d |",
        "| a | b |\n| c | d |\n```",
        "| a | b |\n```\n\n```python\nx\n```",
    ] {
        assert_eq!(index_text(text), text);
    }
    assert_eq!(
        index_text("| a | b |\n| c | d |\n```\n| e | f |\n```\n**g**"),
        "a  b\nc  d\n```\n| e | f |\n```\ng"
    );
}

#[test]
fn values_that_differ_stay_different() {
    let pairs = [
        ("-5", "5"),
        ("−5", "5"),
        ("+5", "5"),
        ("±5", "5"),
        ("5.0", "50"),
        ("1,200", "1.200"),
        ("5%", "5‰"),
        ("5 mm", "5 m"),
        ("5 mg", "5 µg"),
        ("$5", "€5"),
        ("10^3", "10^-3"),
        ("1e6", "1e-6"),
        ("< 5", "> 5"),
        ("≤5", "<5"),
        ("=5", "≠5"),
        ("A-12/3", "A-123"),
        ("A_1", "A1"),
        ("#12", "12"),
        ("v1.2.3", "v12.3"),
        ("C#", "C"),
        ("C++", "C"),
        ("a@b.co", "a.b.co"),
        ("/etc/a", "etc/a"),
        (r"D:\a", "D:a"),
        ("http://a/b?c=1", "http://a/b?c=2"),
        ("*p", "p"),
        ("!a", "a"),
        ("~5", "5"),
        ("台北", "台南"),
        ("(5)", "5"),
        ("[5]", "5"),
        ("5'", "5\""),
    ];
    // In a cell of its own an amount is left out, unless it is whole and opens the row.
    const AMOUNTS: &[&str] = &[
        "-5", "−5", "+5", "5.0", "1,200", "1.200", "5%", "5‰", "$5", "€5", "1e6", "1e-6", "(5)",
    ];
    const WHOLE: &[&str] = &["5", "50", "12"];
    for (a, b) in pairs {
        for (shape, left_out) in [
            ("Load {} on site", &[][..]),
            ("| Load | {} |", &[AMOUNTS, WHOLE]),
            ("| Load | Site |\n| --- | --- |\n| {} | x |", &[AMOUNTS]),
            ("| {} | Site |\n| --- | --- |\n| 1 | x |", &[]),
            ("Load **{}** kN", &[]),
            ("R2C2={}  Load", &[]),
        ] {
            let left_out = |v: &str| left_out.iter().any(|list| list.contains(&v));
            let cell = |v: &str| match shape.contains('|') {
                true => v
                    .replace('\\', "\\\\")
                    .replace('&', "&amp;")
                    .replace('<', "&lt;"),
                false => v.into(),
            };
            let (x, y) = (shape.replace("{}", &cell(a)), shape.replace("{}", &cell(b)));
            let (x, y) = (index_text(&x), index_text(&y));
            assert_eq!(x.contains(a), !left_out(a), "{a} in {x}");
            assert_eq!(y.contains(b), !left_out(b), "{b} in {y}");
            assert!(x != y || left_out(a) && left_out(b));
        }
    }
}

#[test]
fn exact_identifiers_survive_in_every_shape() {
    let markdown = |v: &str| {
        v.replace('\\', "\\\\")
            .replace('|', "\\|")
            .replace('&', "&amp;")
            .replace('<', "&lt;")
    };
    let html = |v: &str| {
        v.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    for id in [
        "ISBN 978-3-16-148410-0",
        "550e8400-e29b-41d4-a716-446655440000",
        "0x1F_FF",
        "fe80::1%en0",
        "10.0.0.1:8080",
        "v2.0.0-rc.1+build.5",
        "SKU-00123/B.7",
        "DE89 3704 0044 0532 0130 00",
        r"\\server\share\a b.txt",
        r"C:\Program Files\x",
        "~/.config/a_b",
        "src/**/test_*.py",
        "^(GET|POST)$",
        "a<b&c>d",
        "x**2 + y**2",
        "user.name+tag@example.co.uk",
        "https://example.org/a?b=1&c=2#d",
        "§ 12(3)",
        "2024-01-02T03:04:05+08:00",
        "ＡＢＣ－１２３",
        "第12條",
        "=SUM(A1:A3)",
    ] {
        for text in [
            format!("See {id} here."),
            format!("Load **{id}** kN"),
            format!("| Part | {} |", markdown(id)),
            format!("| {} | Site |\n| --- | --- |\n| 1 | x |", markdown(id)),
            format!(
                "<table>\n<tr><th>Part</th><th>{}</th></tr>\n</table>",
                html(id)
            ),
        ] {
            let index = index_text(&text);
            assert!(index.contains(id), "{id} in {index}");
        }
        assert!(index_rows(&format!("Part | {} | ", markdown(id))).contains(id));
    }
}

#[test]
fn projection_is_stable_and_never_blank() {
    for text in [
        "| a | b |\n| --- | --- |\n| 1 | **2** |",
        "x | 5 |\n| y | 6",
        "Costs\n|  |  |",
        "<table>\n<tr><td></td></tr>\n</table>",
        "| \\| | a |",
        "Intro\n\n| Costs |\n| Item | EUR |\n| --- | --- |\n| Rent | 5 |\n\nEnd",
        "a|b\n---|---\n1|2",
        r"| C:\\tmp | a \| b | 5 &lt; 6 &amp; 7 | one<br>two |",
        "| **Total** | `a \\| b` |",
        "ump | 5 |\n| Valve | 6 |\n| Se",
        "|x|\n| a | b |\n| c | d |",
        "<table>\n<tr><th>A &amp; B</th></tr>\n<tr><td>1 &lt; 2</td></tr>\n</table>",
        "<table>\n<tr><th>A & B</th></tr>\n<tr><td>1 < 2 > 0</td></tr>\n</table>",
        "wspan=\"2\">Item</td><td>B</td></tr>\n<tr><td>1</td><td cols",
        "**Total** 12, **-5 °C** and (**a**).",
        "***Note:*** use **C++**",
        "共**十二**個，**總計**：12",
        "**kw: `**kwargs`** and **x**",
        "| a | b |\n| c | d |\n```\n| e | f |\n```\n**g**",
    ] {
        let once = index_text(text);
        assert_eq!(index_text(&once), once, "{text}");
        assert!(!once.trim().is_empty());
        assert!(!index_rows(text).trim().is_empty());
    }
}

/// Mark characters may go, and digits where they fill a cell. Every other character stays, in its
/// order, on any input.
#[test]
fn random_fragments_keep_every_other_character() {
    const PIECES: &[&str] = &[
        "a", "b", "5", "-", "|", " | ", "**", "*", " ", "\n", ":", "---", "`", "```", "~~~", "#",
        "x", "é", "台", "| --- |", "|  |", "\n| ", " |\n",
    ];
    let content = |text: &str| -> String {
        text.chars()
            .filter(|c| !"|*-: \t\n5".contains(*c))
            .collect()
    };
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..20_000 {
        let size = 1 + next(30);
        let text: String = (0..size).map(|_| PIECES[next(PIECES.len())]).collect();
        let once = index_text(&text);
        let twice = index_text(&once).into_owned();
        for out in [index_rows(&text).into_owned(), twice, once.into_owned()] {
            assert_eq!(content(&out), content(&text), "{text:?} -> {out:?}");
            assert!(!out.trim().is_empty() || text.trim().is_empty(), "{text:?}");
        }
    }
}

#[test]
fn hostile_marks_take_linear_time() {
    // Quadratic work on a megabyte would not finish.
    for unit in [
        "|",
        "| ",
        "*",
        "** ",
        "**a",
        "`",
        "`` ` ",
        "\\",
        "<",
        "<td>",
        "</td><td",
        "&",
        "| a | b |\n",
        "| a |\n",
        "| a | b |\nx | y\n",
        "x | y\n",
        "| --- | --- |\n",
        "```\n",
        "```a\n",
        "\n",
        "é**",
        "<sup>",
        "</sub>",
        "`<sup>",
        "10<sup>10<sup>3</sup></sup>",
        "**a `b` ",
        "**a `b`** ",
        "| **a**<br>`b`<br> |\n",
    ] {
        let text = unit.repeat((1 << 20) / unit.len());
        index_text(&text);
        index_rows(&text);
    }
}

#[test]
fn passages_carry_separate_text_for_the_index() {
    let doc = load(
        "a.md",
        "# Plan **2024**\n\n## Costs\n\n| Item | EUR |\n| --- | --- |\n| Pump | -5.2 |\n| A \\| B | 1e-6 |\n\n\
         Text with **bold** and x | y.\n\n```sh\ncat a | grep **b**\n```\n",
    );
    let all = passages(&doc, 400, 400, 0).unwrap();
    let costs = passage(&all, "Pump");
    assert_eq!(
        costs.text,
        "| Item | EUR |\n| --- | --- |\n| Pump | -5.2 |\n| A \\| B | 1e-6 |"
    );
    assert_eq!(
        costs.index_text,
        "Plan 2024 › Costs\nItem  EUR\nPump\nA | B"
    );
    let rest = passage(&all, "Text with");
    assert_eq!(
        rest.text,
        "Text with **bold** and x | y.\n```sh\ncat a | grep **b**\n```"
    );
    assert_eq!(
        rest.index_text,
        "Plan 2024 › Costs\nText with bold and x | y.\n```sh\ncat a | grep **b**\n```"
    );
    // The path is not repeated for a passage that opens with its own heading.
    assert_eq!(passage(&all, "## Costs").index_text, "Plan 2024 › Costs");
    assert_eq!(passage(&all, "# Plan").index_text, "Plan 2024");
}

#[test]
fn a_row_that_is_cut_repeats_its_label_and_its_column_names() {
    let doc = load(
        "a.csv",
        &format!("id,note\n7,{}\n8,-9\n", "word ".repeat(30)),
    );
    let all = passages(&doc, 60, 60, 0).unwrap();
    // The names stand before the values, so no passage shows them alone, and the first one cites them.
    let cut = &all[..all.len() - 1];
    assert!(cut.len() > 2);
    assert_eq!((cut[0].block_ids.len(), cut[1].block_ids.len()), (2, 1));
    let mut words = 0;
    for p in cut {
        assert!(p.text.starts_with("id: 7\nnote: word"), "{}", p.text);
        assert_eq!(p.index_text, p.text);
        words += p.text.matches("word").count();
    }
    assert_eq!(words, 30);
    let last = &all[all.len() - 1];
    assert_eq!(last.text, "id | note\n| 8 | -9 |");
    assert_eq!(last.index_text, "id  note\n8");
}

#[test]
fn merged_cells_stand_below_the_names_of_their_columns() {
    let table = |cell: &str| {
        format!(
            "<h1>Site</h1><table><tr><th>Item</th><th colspan=2>EUR</th></tr>\
             <tr><td rowspan=2>Pump</td><td>1 | 2</td><td>{cell}</td></tr><tr><td>4</td></tr></table>"
        )
    };
    let doc = load("a.html", &table("-3 &lt; x"));
    let all = passages(&doc, 400, 400, 0).unwrap();
    let grid = passage(&all, "Pump");
    // A cell that reaches down is in each of its rows, but read once for the index.
    assert_eq!(
        grid.text,
        "Item | EUR | EUR\n| Pump | 1 \\| 2 | -3 < x |\n| Pump | 4 |"
    );
    assert_eq!(grid.index_text, "Site\nItem  EUR\nPump  1 | 2  -3 < x");
    // A long cell is cut. Each piece drops its own separators only.
    let doc = load("a.html", &table(&"word ".repeat(60)));
    let all = passages(&doc, 80, 80, 0).unwrap();
    for p in &all {
        assert!(p.index_text.chars().count() <= 80);
        assert!(!p.index_text.replace("1 | 2", "").contains(" | "));
    }
    let words = all.iter().map(|p| p.text.matches("word").count());
    assert_eq!(words.sum::<usize>(), 60);
}

#[test]
fn index_text_respects_the_limit_and_keeps_code_and_records() {
    let record = "{\"a\": \"x | y\", \"b\": \"**z**\"}";
    for p in passages(&load("a.json", record), 400, 400, 0).unwrap() {
        assert_eq!(p.index_text, p.text);
    }
    // The middle of a long block shows no fence, but its kind is known.
    let code = format!("```\n{}```\n", "| a | **b** |\n".repeat(20));
    let all = passages(&load("a.md", &code), 60, 60, 0)
        .unwrap()
        .into_iter()
        .map(|p| (p.index_text, p.text))
        .collect::<Vec<_>>();
    assert!(all.len() > 4 && all.iter().all(|(index, text)| index == text));
    let long = "word ".repeat(40);
    let source = format!(
        "# {}\n\n## Near\n\n{long}\n\n| a | b |\n| --- | --- |\n| {long} | {long} |\n\n{}\n",
        "Far ".repeat(30),
        &long[..100]
    );
    let doc = load("a.md", &source);
    for size in [1, 2, 7, 60, 200, 5000] {
        let all = passages(&doc, size, size, 0).unwrap();
        for p in &all {
            assert!(p.index_text.chars().count() <= size);
            assert!(!p.index_text.trim().is_empty() || p.text.trim().is_empty());
        }
        if size == 200 {
            // The whole path would take more than half of the limit, so the nearest heading stands in.
            assert!(all.iter().any(|p| p.index_text.starts_with("Near\nword")));
        }
    }
}

#[test]
fn a_huge_heading_is_not_copied_into_every_passage() {
    let source = format!("# {}\n\n{}", "x".repeat(1 << 20), "word\n\n".repeat(20_000));
    let doc = load("a.md", &source);
    assert!(passages(&doc, 5, 5, 0).unwrap().len() >= 20_000);
}

#[test]
fn line_breaks_in_a_cell_are_one_space_and_no_cell_boundary() {
    for row in [
        "<tr><td>Grand<br> Total</td><td>7 m</td></tr>",
        "<tr><td>Grand<br>Total</td><td>7 m</td></tr>",
        "<tr><td>Grand<br> <br> Total<br> </td><td>7 m</td></tr>",
        "| Grand<br>Total | 7 m |",
        "| Grand<br><br>Total<br> | 7 m |",
    ] {
        assert_eq!(index_rows(row), "Grand Total  7 m", "{row}");
    }
    let page = "<table><tr><th colspan=2>Year</th></tr><tr><td>Grand<br><br>Total</td><td>7 m</td></tr></table>";
    let doc = load("page.html", page);
    assert!(doc.content.contains("Grand<br> Total"), "{}", doc.content);
    assert_eq!(index_text(&doc.content), "Year\nGrand Total  7 m");
}

#[test]
fn row_values_keep_amounts_and_escapes_only_for_complete_tables() {
    let head = "Messungen\n| Ort | Wert |\n| --- | ---: |\n";
    let values = |body: &str| doctwill::table_values(&format!("{head}{body}"));
    let (names, rows) = values("| A \\| B | 1,20 |\n| Süd | ３４％ |").unwrap();
    assert_eq!(names, "Ort  Wert");
    assert_eq!(rows, ["A | B  1,20", "Süd  ３４％"]);
    for body in [
        "| A | 1 |",
        "| A | 1 |\n| B |",
        "| A | 1 |\n| B | 2 |\nNotes",
        "| A | 1 |\n| B | 2 |\n| --- | --- |",
        "| A-1 | - |\n| B-2 | — |",
        "| A | 2024 |\n| B | 2025 |",
    ] {
        assert!(values(body).is_none(), "{body}");
    }
}
