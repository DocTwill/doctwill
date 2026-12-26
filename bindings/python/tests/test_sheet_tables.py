"""What a worksheet shows: the text of its cells, and which rows and columns form one table."""

import datetime as dt
import re
import zipfile

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")


def ranges(doc):
    return [t["range"] for t in doc.tables]


def cells(doc, n=0):
    return {(c["row"], c["column"]): c["text"] for c in doc.tables[n]["cells"]}


def book(path, rows, *, bold=(), hide_rows=(), hide_columns=(), then=None):
    """Rows are keyed by their one-based number. ``None`` leaves a cell empty."""
    with writer.Workbook(path) as wb:
        s = wb.add_worksheet("Data")
        heavy = wb.add_format({"bold": True})
        date = wb.add_format({"num_format": "yyyy-mm-dd"})
        for n, values in rows.items():
            for c, value in enumerate(values):
                if isinstance(value, dt.date):
                    s.write_datetime(n - 1, c, value, date)
                elif value is not None:
                    s.write(n - 1, c, value, heavy if n in bold else None)
        for n in hide_rows:
            s.set_row(n - 1, None, None, {"hidden": True})
        for name in hide_columns:
            s.set_column(f"{name}:{name}", None, None, {"hidden": True})
        if then:
            then(wb, s)
    return doctwill.load(path, include_table_cells=True)


# ---------------------------------------------------------------- display


@pytest.mark.parametrize(
    ("value", "code", "shown"),
    [
        (0.1 + 0.2, "General", "0.3"),
        (1234.5678, "#,##0.00", "1,234.57"),
        (1.005, "0.00", "1.01"),
        (2.5, "0", "3"),
        (0.12345, "0.0%", "12.3%"),
        (1234567, '#,##0,"k"', "1,235k"),
        (-5, "General;-General", "-5"),
        (-1234.5, "#,##0.00;[Red](#,##0.00)", "(1,234.50)"),
        (-1234.5, "#,##0.00;[Red]#,##0.00", "-1,234.50"),
        (0, '#,##0;-#,##0;"-"', "-"),
        (1e20, "0", "100000000000000000000"),
        (0.5, "0.00000000000%", "50.00000000000%"),
        (1234.5, '#,##0.000000000000 "kg"', "1,234.500000000000 kg"),
        (1234.0, "0,.00", "1.23"),
        (0.4375, "h:mm", "10:30"),
        (45000, 14, "2023-03-15"),
        (45000.5, 22, "2023-03-15 12:00"),
        (45000.999999, "yyyy-mm-dd hh:mm", "2023-03-16 00:00"),
        (2958465.999988426, "yyyy-mm-dd hh:mm:ss", "9999-12-31 23:59:59"),
        (2958465.75, "hh:mm:ss", "18:00:00"),
        (-1, "yyyy-mm-dd", "-1"),
        (12345.678, "0.00E+00", "1.23E+04"),
        (9.995, "0.00E+00", "1.00E+01"),
        (-1234.5, '\\$#,##0.00_);"($"#,##0.00\\)', "($1,234.50)"),
        (-1234.5, '0.00;"-"0.00', "-1234.50"),
        # A negative section with words or symbols of its own writes the sign itself.
        (-100, '#,##0.00 "Dr";#,##0.00 "Cr"', "100.00 Cr"),
        (-0.05, '"▲"0.0%;"▼"0.0%', "▼5.0%"),
        (-7, '[<0]"neg "0;"pos "0', "neg 7"),
        (-2.5, "[Red][<0]0.00;[Blue]0.00", "-2.50"),
        (1.5, "# ?/?", "1 1/2"),
        (7, "000", "007"),
        # A slash in quotes or behind a backslash is text, not the bar of a fraction.
        (20260314, "0000\\/00\\/00", "2026/03/14"),
        (20260314, '0000"/"00"/"00', "2026/03/14"),
        (-1234, '00\\/00_);(00"/"00)', "(12/34)"),
    ],
)
def test_displayed_number(tmp_path, value, code, shown):
    path = tmp_path / "n.xlsx"
    with writer.Workbook(path) as wb:
        s = wb.add_worksheet()
        s.write("A1", "Value")
        s.write_number("B1", value, wb.add_format({"num_format": code}))
    assert cells(doctwill.load(path, include_table_cells=True))[1, 2] == shown


def test_dates_counted_from_1904(tmp_path):
    path = tmp_path / "1904.xlsx"
    with writer.Workbook(path, {"date_1904": True}) as wb:
        s = wb.add_worksheet()
        for n, (value, code) in enumerate([(0, "yyyy-mm-dd"), (0.5, "yyyy-mm-dd hh:mm"), (43538, 14)], 1):
            s.write(n - 1, 0, f"Day {n}")
            s.write_number(n - 1, 1, value, wb.add_format({"num_format": code}))
    shown = cells(doctwill.load(path, include_table_cells=True))
    assert [shown[n, 2] for n in (1, 2, 3)] == ["1904-01-01", "1904-01-01 12:00", "2023-03-15"]


def test_values_hidden_by_their_format_stay_typed(tmp_path):
    path = tmp_path / "hidden.xlsx"
    with writer.Workbook(path) as wb:
        s = wb.add_worksheet()
        s.write_row("A1", ["Item", "Count", "Secret"])
        s.write("A2", "Bolts")
        s.write("B2", 0, wb.add_format({"num_format": "0;-0;;@"}))
        s.write("C2", 4711, wb.add_format({"num_format": ";;;"}))
        s.write("A3", True)
        s.write_formula("B3", "=1/0", None, "#DIV/0!")
        s.write("C3", "x", wb.add_format({"num_format": '0;-0;0;"<"@">"'}))
    doc = doctwill.load(path, include_table_cells=True)
    assert "4711" not in doc.content
    shown = cells(doc)
    assert (2, 2) not in shown and (2, 3) not in shown
    assert shown[3, 1] == "TRUE"
    assert shown[3, 2] == "#DIV/0!"
    assert shown[3, 3] == "<x>"
    # The stored values stay in the typed layer
    with doctwill.read_workbook(path) as typed:
        (table,) = typed.sheets[0].tables
        assert next(row.values for row in table.iter_rows()) == ("Bolts", 0, 4711)


def test_cells_tell_the_value_behind_their_text(tmp_path):
    path = tmp_path / "values.xlsx"
    with writer.Workbook(path) as wb:
        s = wb.add_worksheet()
        share, sum_, day, gone = (
            wb.add_format({"num_format": code}) for code in ("0.0%", "#,##0.00", "d mmm", ";;;")
        )
        s.write_row("A1", ["Item", "Note", "Share", "Sum", "Start"])
        for n in (2, 3, 4):
            s.write_row(f"A{n}", [f"item-{n}", "inner"])
            s.write(f"C{n}", n + 0.12345, share)
            s.write(f"D{n}", n * 1000.126, sum_)
            s.write(f"E{n}", 45320 + n, day)
        s.write("D4", 4711, gone)
        s.set_column("B:B", None, None, {"hidden": True})
        # A table beside it that starts in another row, with a value behind a merged area
        s.merge_range("G2:G3", "Team", None)
        s.write("G3", 0.75, share)
        s.write_row("H2", ["Rate", "Plain"])
        s.write("H3", 0.5, share)
        s.write_row("G4", ["North", 0.25, 7.5])
        s.write("H4", 0.255, share)
        s.write("I3", 8)
    doc = doctwill.load(path, include_table_cells=True)
    assert ranges(doc) == ["A1:E4", "G2:I4"]
    values = [{(c["row"], c["column"]): c["value"] for c in t["cells"] if "value" in c} for t in doc.tables]
    assert values[0] == {
        (2, 2): "2.12345",
        (2, 3): "2000.252",
        (2, 4): "2024-01-31",
        (3, 2): "3.12345",
        (3, 3): "3000.378",
        (3, 4): "2024-02-01",
        (4, 2): "4.12345",
        (4, 4): "2024-02-02",
    }
    assert cells(doc)[2, 2] == "212.3%" and cells(doc)[2, 4] == "31 Jan"
    assert values[1] == {(2, 2): "0.5", (3, 2): "0.255"}
    # They are no part of what is read or searched, and are there only with the cells.
    plain = doctwill.load(path)
    assert plain.content == doc.content and plain.passages() == doc.passages()
    assert not any(value in doc.content for part in values for value in part.values())
    assert "4711" not in str(doc.to_dict())


def test_cells_that_show_nothing_are_empty(tmp_path):
    path = tmp_path / "blank.xlsx"
    with writer.Workbook(path) as wb:
        s = wb.add_worksheet()
        s.write_row("A1", ["Item", "Sum", " ", "Team", "Score"])
        for n in range(2, 5):
            s.write_row(f"A{n}", [f"item-{n}", n * 3.5, "\xa0 ", f"team-{n}", n * 1.5])
        for n in range(5, 9):
            s.write_formula(f"A{n}", f'=IF(H{n}="","",H{n})', None, "-")
            s.write(f"B{n}", "  ")
        s.write_row("A9", ["Code", "Use"])
        s.write_row("A10", ["x", 7.5])
    # The result of a formula is an empty text when its cell has the type of a text
    with zipfile.ZipFile(path) as old, zipfile.ZipFile(tmp_path / "t.xlsx", "w") as new:
        for name in old.namelist():
            data = old.read(name)
            new.writestr(name, data.replace(b"<v>-</v>", b"<v></v>") if "sheet1" in name else data)
    doc = doctwill.load(tmp_path / "t.xlsx", include_formulas=True)
    assert ranges(doc) == ["A1:B4", "D1:E4", "A9:B10"]
    assert doc.metadata["formulas"][0]["cached"] == ""
    assert "uncached_formulas" not in doc.metadata


# ---------------------------------------------------------------- one blank row

HEADER = ["Field", "Type", "Meaning"]


@pytest.mark.parametrize(
    ("rows", "bold"),
    [
        # Every entry after a blank row
        ({1: HEADER, 2: ["id", "int", "key"], 4: ["name", "str", "label"], 6: ["age", "int", "years"]}, (1,)),
        # A header, a blank row and the data
        ({1: ["Month", "Sites", "Hours"], 3: ["May", 4, 5.5], 4: ["June", 5, 6.5]}, ()),
        ({1: HEADER, 3: ["id", "int", "key"], 4: ["name", "str", "label"]}, ()),
        # A title, a unit and three header rows
        (
            {
                1: ["Energy report"],
                2: ["in thousand tonnes"],
                3: [None, "Coal", "Oil"],
                4: [None, "Stock", "Use"],
                5: ["Region", "May", "June"],
                7: ["North", 10.5, 11.5],
                8: ["South", 12.5, 13.5],
            },
            (),
        ),
        # Totals, with labels that have no header
        ({1: [None, 2023, 2024], 2: ["Wages", 10, 11.5], 4: ["Total", 10, 11.5]}, ()),
        # A group that starts with its name
        ({1: ["Item", "Sum"], 2: ["a", 3000], 4: ["Second group"], 5: ["b", 4000]}, ()),
        # Columns with nothing to compare
        ({1: ["Item", "Sum", "Note"], 2: ["a", 3000], 4: ["b", 4000, "late"]}, ()),
        # A group whose name has a number, below the header and below another group
        (
            {1: ["No", "Item", "Sum"], 3: ["A.", "Income"], 4: [None, "Rent", 3000], 5: [None, "Fees", 500]},
            (),
        ),
        (
            {
                1: ["No", "Item", "Sum"],
                2: ["1", "Rent", 3000],
                4: ["B.", "Costs"],
                5: ["2", "Wages", 400],
                6: ["3", "Power", 70],
            },
            (),
        ),
        # Two columns of labels, of which one has no name
        (
            {
                1: ["Code", None, "Sum"],
                3: ["Income"],
                4: ["6", "Rent", 3000],
                5: ["7", "Fees", 500],
            },
            (),
        ),
    ],
)
def test_one_blank_row_inside_a_table(tmp_path, rows, bold):
    doc = book(tmp_path / "t.xlsx", rows, bold=bold)
    last = max(rows)
    (table,) = doc.tables
    assert table["range"] == f"A1:{'ABC'[table['columns'] - 1]}{last}"
    # The blank row stays, so that row numbers still lead to the cell
    assert table["rows"] == last
    expected = {(r, c): str(v) for r, row in rows.items() for c, v in enumerate(row, 1) if v is not None}
    assert cells(doc) == expected


@pytest.mark.parametrize(
    ("rows", "bold"),
    [
        # Two blank rows
        ({1: HEADER, 2: ["id", "int", "key"], 5: ["name", "str", "label"]}, ()),
        # The same header again
        ({1: HEADER, 2: ["id", "int", "key"], 4: HEADER, 5: ["name", "str", "label"]}, ()),
        # A header of its own over numbers
        ({1: ["Item", "Sum"], 2: ["a", 3000], 4: ["Team", "Score"], 5: ["b", 4000]}, ()),
        ({1: ["Item", "Sum"], 2: ["a", 3000], 4: ["Costs", 2023], 5: ["b", 4000]}, ()),
        # A header of its own in bold type over text
        (
            {1: HEADER, 2: ["id", "int", "key"], 4: ["Code", "Unit", "Use"], 5: ["m", "metre", "length"]},
            (1, 4),
        ),
        # A single header over numbers, after the filters of a pivot table
        (
            {
                1: ["Year", 2023],
                2: ["Area", "(All)"],
                4: [None, "Total"],
                5: ["North", 12.5],
                6: ["South", 7.5],
            },
            (),
        ),
        # More columns
        ({1: ["Item", "Sum"], 2: ["a", 3000], 4: ["b", 4000, 5000]}, ()),
        # Other kinds of value
        ({1: ["Item", "Sum"], 2: ["a", 3000], 3: ["b", 9.5], 4: ["c", 8.5], 5: ["d", 1], 7: [7000, "x"]}, ()),
        ({1: ["Item", "Sum"], 2: ["a", 3000], 4: ["b", dt.date(2024, 5, 1)]}, ()),
        # A note after numbers
        ({1: ["Item", "Sum"], 2: ["a", 3000], 4: ["Source", "Registry"]}, ()),
        # Numbered weeks are a header of its own
        (
            {
                1: ["Week", 1, 2, 3],
                2: ["Ann", 7.5, 8, 6],
                4: ["Week", 4, 5, 6],
                5: ["Ann", 8.5, 8, 7],
            },
            (),
        ),
        # A short list of texts above a table with as many columns
        (
            {
                1: ["Name", "Role", "Team", "Street", "City", "Phone"],
                2: ["Ann", "Lead", "Red", "1 Main", "Aton", "555-01"],
                3: ["Bob", "Aide", "Red", "2 Main", "Bton", "555-02"],
                4: ["Cid", "Aide", "Blue", "3 Main", "Aton", "555-03"],
                6: ["Item", "Unit", "Stock", "Sold", "Price", "Left"],
                7: ["Bolt", "box", 40, 12, 3.5, 28],
            },
            (),
        ),
        # Two blank rows, also before totals
        ({1: ["Item", "May", "June"], 2: ["a", 3000, 2000], 3: ["b", 10, 20], 6: ["Sum", 3010, 2020]}, ()),
        # A title line over an unformatted header
        ({1: ["Report", "Internal", "v2"], 3: ["Code", "Meaning"], 4: ["m", "metre"]}, ()),
        # A single column
        ({1: ["First line"], 3: ["Second line"]}, ()),
    ],
)
def test_one_blank_row_between_tables(tmp_path, rows, bold):
    doc = book(tmp_path / "t.xlsx", rows, bold=bold)
    assert len(doc.tables) == 2, ranges(doc)
    for row in rows.values():
        for value in row:
            assert value is None or str(value) in doc.content


def test_a_merged_title_opens_a_section_of_the_table(tmp_path):
    rows = {1: ["Agency", "Granted", "Refused"], 2: ["Farming"], 3: ["Seeds", 5, 6], 4: ["Soil", 7, 9]}
    rows |= {6: ["Justice"], 7: ["Courts", 3, 4], 8: ["Police", 8, 2]}
    path = tmp_path / "t.xlsx"

    def titles(wb, s):
        for row in ("A2:C2", "A6:C6"):
            s.merge_range(row, rows[int(row[-1])][0])

    doc = book(path, rows, then=titles)
    (table,) = doc.tables
    assert (table["range"], table["headers"], table["header_rows"]) == (
        "A1:C8",
        ["Agency", "Granted", "Refused"],
        [1],
    )
    passages = [c["text"] for r in doctwill.ingest(str(path)) for c in r.chunks]
    assert any("Granted" in text and "Justice" in text and "Courts" in text for text in passages)
    # A title over the values alone names them, so that a table of its own begins
    for values in ([3, 4], ["-", 4]):
        rows |= {6: [None, "Complaints"], 7: ["Courts", *values], 8: ["Police", *values]}
        doc = book(tmp_path / "u.xlsx", rows, then=lambda wb, s: s.merge_range("B6:C6", "Complaints"))
        assert ranges(doc) == ["A1:C4", "A6:C8"]


def test_a_title_over_labels_and_values_names_no_column(tmp_path):
    rows = {1: ["Rank", "Country", "Rate", "Share"], 3: [None, "High income"], 4: ["1", "Norway", 97.1, 3.5]}
    rows |= {5: ["2", "Japan", 95.2, 4.5], 7: [None, "Low income"], 8: ["3", "Chad", 40.9, 1.25]}

    def titles(wb, s):
        s.merge_range("B3:D3", "High income")
        s.merge_range("B7:D7", "Low income")

    doc = book(tmp_path / "t.xlsx", rows, then=titles)
    (table,) = doc.tables
    assert (table["range"], table["headers"], table["header_rows"]) == ("A1:D8", rows[1], [1])


def test_a_form_below_a_table_is_a_table_of_its_own(tmp_path):
    # The names of the second one are merged, so that its values stand beside them
    rows = {
        1: ["Asset", "Code", "Before", "After"],
        2: ["Land", "010", 500, 700],
        3: ["Stock", "020", 40, 60],
    }
    rows |= {5: ["Item", None, "Amount"], 6: ["Sales", None, 9, 8], 7: ["Costs", None, 5, 7]}
    doc = book(tmp_path / "t.xlsx", rows, then=lambda wb, s: s.merge_range("C5:D5", "Amount"))
    assert ranges(doc) == ["A1:D3", "A5:D7"]
    # Fields and their values, and below them a list with other names
    rows = {1: ["cluster", "All"], 2: ["month", "All"], 4: ["type", "short", "name"]}
    rows |= {n: [f"type {n}", f"short {n}", f"name {n}"] for n in range(5, 9)}
    assert ranges(book(tmp_path / "u.xlsx", rows)) == ["A1:B2", "A4:C8"]


def test_tables_beside_each_other_have_labels_without_a_name(tmp_path):
    rows = {1: [None, "Level", "Rate", None, None, "Level", "Rate"]}
    for n in range(3, 9):
        month = dt.date(2024, n, 1)
        rows[n] = [month, 2500 + n * 7, 60.5 + n, None, month, 900 + n * 3, 20.5 + n]
    doc = book(tmp_path / "t.xlsx", rows)
    assert ranges(doc) == ["A1:C8", "E1:G8"]
    assert [t["headers"] for t in doc.tables] == [["", "Level", "Rate"]] * 2


def grouped(first=1, gap=2):
    """Groups of one table, each below blank rows and a title of its own."""
    rows = {first: ["Agency", "Granted", "Refused"]}
    at, truth = first + 1, {}
    for n, (title, labels) in enumerate(
        {"Farming": ["Seeds", "Soil"], "Justice": ["Courts", "Police", "Prisons"]}.items()
    ):
        rows[at] = [title]
        for i, label in enumerate(labels, 1):
            rows[at + i] = [label, 10 * n + i, 20 * n + i + 0.5]
            truth[label] = (title, rows[at + i][1:])
        at += len(labels) + 1 + gap
    return rows, truth


def ods(path, rows, *, merged=()):
    """The same rows in an ODS file. Each range of ``merged`` is one cell."""
    text = "urn:oasis:names:tc:opendocument:xmlns:"
    spans, covered = {}, set()
    for box in merged:
        left, top, right, bottom = re.fullmatch(r"([A-Z])(\d+):([A-Z])(\d+)", box).groups()
        high, wide = range(int(top), int(bottom) + 1), range(ord(left) - 65, ord(right) - 64)
        first, *others = ((n, c) for n in high for c in wide)
        spans[first] = f' table:number-rows-spanned="{len(high)}" table:number-columns-spanned="{len(wide)}"'
        covered.update(others)
    out = []
    for n in range(1, max(rows) + 1):
        out.append("<table:table-row>")
        values = [*rows.get(n, []), *[None] * 26] if covered else rows.get(n, [])
        for c, value in enumerate(values):
            if (n, c) in covered:
                out.append("<table:covered-table-cell/>")
            elif value is None:
                out.append("<table:table-cell/>")
            else:
                kind = "string" if isinstance(value, str) else f'float" office:value="{value}'
                cell = f'table:table-cell{spans.get((n, c), "")} office:value-type="{kind}"'
                out.append(f"<{cell}><text:p>{value}</text:p></table:table-cell>")
        out.append("</table:table-row>")
    names = " ".join(f'xmlns:{n}="{text}{n}:1.0"' for n in ("office", "table", "text"))
    content = (
        f'<office:document-content {names} office:version="1.3"><office:body><office:spreadsheet>'
        f'<table:table table:name="Data">{"".join(out)}</table:table>'
        "</office:spreadsheet></office:body></office:document-content>"
    )
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/vnd.oasis.opendocument.spreadsheet")
        z.writestr("content.xml", content)
    return doctwill.load(path, include_table_cells=True)


@pytest.mark.parametrize("make", [book, ods])
@pytest.mark.parametrize("gap", [2, 5])
def test_groups_below_blank_rows_have_the_names_of_the_header_above(tmp_path, make, gap):
    rows, truth = grouped(gap=gap)
    path = tmp_path / ("t.xlsx" if make is book else "t.ods")
    first, second = make(path, rows).tables
    assert (first["header_rows"], first.get("header_table")) == ([1], None)
    assert (second["headers"], second["header_rows"], second["header_table"]) == (rows[1], [], 0)
    # Each passage has the names, and the title of its group alone
    passages = [c["text"] for r in doctwill.ingest(str(path)) for c in r.chunks]
    for label, (title, values) in truth.items():
        (text,) = [text for text in passages if label in text]
        assert "Agency | Granted | Refused" in text and title in text, text
        assert f"{label} | {values[0]} | {values[1]}" in text, text


@pytest.mark.parametrize("kind", ["xlsx", "xlsm", "ods"])
@pytest.mark.parametrize("value", [53, 2022])
def test_a_title_between_names_and_values_keeps_the_names(tmp_path, kind, value):
    path = tmp_path / f"t.{kind}"
    make = ods if kind == "ods" else book
    names = ["Site", "Opened", "Closed"]
    rows = {
        1: names,
        3: ["(a) Northern region"],
        5: ["Dock", value, value + 5],
        6: ["Mill", value + 3, value + 4],
    }
    first, title, last = make(path, rows).tables
    assert first["headers"] == names and "header_table" not in title
    assert (last["headers"], last["header_rows"], last.get("header_table")) == (names, [], 0)
    (item,) = doctwill.ingest(path)
    assert any("Site | Opened | Closed" in c["text"] and "Dock" in c["text"] for c in item.chunks)


@pytest.mark.parametrize("between", [12, 2022, dt.date(2024, 8, 4)])
def test_an_isolated_value_is_not_a_title_between_names_and_numbers(tmp_path, between):
    rows = {1: ["Site", "Rent", "Fuel"], 3: [between], 5: ["Dock", 18, 21], 6: ["Mill", 23, 11]}
    assert "header_table" not in book(tmp_path / "t.xlsx", rows).tables[-1]


def test_names_reach_only_rows_that_fit_them(tmp_path):
    header, data = ["Agency", "Granted", "Refused"], {2: ["Seeds", 5, 6], 3: ["Soil", 7, 9]}

    def last(below):
        return book(tmp_path / "t.xlsx", {1: header} | data | below).tables[-1]

    day = dt.date(2024, 1, 1)
    for n, below in enumerate(
        [
            # Words above the values, dates, a column that has no name, and a label with its value
            {6: ["Office", "Open", "Shut"], 7: ["North", 3, 4], 8: ["South", 8, 2]},
            {6: ["Law", day, day], 7: ["Tax", day, day]},
            {6: ["Law", 3, 4, 5], 7: ["Tax", 8, 2, 1]},
            {6: ["Rate", 1.25]},
        ]
    ):
        assert "header_table" not in last(below), n
    # Labels below the name of a column of values are those of a table at its side
    wide = {1: ["Year", "Kind", "Men", "Women"], 2: [2023, "Old", 5, 6], 3: [2024, "New", 7, 9]}
    beside = {6: [None, None, "Rate", 3, 4], 7: [None, None, "Share", 8, 2]}
    longer = {n: [*row, 4 * n] for n, row in wide.items()} | {1: [*wide[1], "Total"]}
    assert "header_table" not in book(tmp_path / "t.xlsx", longer | beside).tables[-1]
    # A sum can have its label in the first column, whatever that holds
    table = book(tmp_path / "t.xlsx", wide | {6: ["Total", None, 12, 15]}).tables[-1]
    assert (table["headers"], table["header_table"]) == (wide[1], 0)
    # What stands between belongs to neither, and the rows below it are not of the first table
    between = {6: ["Law", day, day], 7: ["Tax", day, day], 10: ["x", 3, 4], 11: ["y", 8, 2]}
    assert "header_table" not in last(between)
    # The nearest header counts
    again = {6: ["Office", "Open", "Shut"], 7: ["North", 3, 4], 10: ["South", 8, 2], 11: ["East", 1, 2]}
    table = last(again)
    assert (table["headers"], table["header_table"]) == (["Office", "Open", "Shut"], 1)


def below(*rows, top=(["Site", "Rent", "Wages", "Fuel"],)):
    """A table of numbers with these rows right below it, then two more rows of numbers."""
    values = [["Ulm", 120.5, 310.25, 7.5], ["Jena", 98.75, 287.5, 6.25], ["Trier", 77.5, 201.25, 9]]
    rows = [*top, *values, *rows, ["Celle", 14.5, 22.25, 3.5], ["Gotha", 9.75, 17.5, 4]]
    return {n: row for n, row in enumerate(rows, 1)}


@pytest.mark.parametrize("make", [book, ods])
@pytest.mark.parametrize(
    ("rows", "header"),
    [
        # A title and names of its own
        ([["Staff"], ["Office", "Clerks", "Drivers", "Guards"]], 2),
        ([["Staff"], ["(persons)"], ["Office", "Clerks", "Drivers", "Guards"]], 3),
        ([["Staff"], ["", "", "", "persons"], ["Office", "Clerks", "Drivers", "Guards"]], 3),
        # Two rows of names, whose lower one says the same twice
        ([["Staff"], ["Office", "Town", "", "Land"], ["", "Men", "Women", "Men"]], 3),
        # Some of the same names again, and all of them below another title or beside another corner
        ([["Office", "Rent", "Wages", "Guards"]], 1),
        ([["Last year"], ["Site", "Rent", "Wages", "Fuel"]], 2),
        ([["Closed sites", "Rent", "Wages", "Fuel"]], 1),
        # Names without a title, below the name that the labels have, or below none
        ([["Site", "Clerks", "Drivers", "Guards"]], 1),
        ([["", "Clerks", "Drivers", "Guards"]], 1),
    ],
)
def test_names_below_the_values_of_a_table_begin_another_one(tmp_path, make, rows, header):
    path = tmp_path / ("t.xlsx" if make is book else "t.ods")
    doc = make(path, below(*rows))
    assert ranges(doc) == ["A1:D4", f"A5:D{6 + len(rows)}"]
    upper, lower = doc.tables
    assert (upper["headers"], upper["header_rows"]) == (["Site", "Rent", "Wages", "Fuel"], [1])
    assert lower["header_rows"][-1] == header
    assert [name.split(" / ")[-1] for name in lower["headers"][1:]] == rows[-1][1:]
    # A passage about the lower table says its title and its names above the rows
    (text,) = [c["text"] for r in doctwill.ingest(str(path)) for c in r.chunks if "Celle" in c["text"]]
    above = text[: text.index("Celle")]
    for cell in filter(None, [rows[0][0], *rows[-1]]):
        assert above.rindex(cell) > above.find("Trier")


def beside(left, right):
    """Rows with one part in the columns A to C and another one in E to G."""
    size = max(len(left), len(right))
    rows = zip(*(part + [[]] * (size - len(part)) for part in (left, right)), strict=True)
    return {n: [*a, *[None] * (3 - len(a)), None, *b] for n, (a, b) in enumerate(rows, 1)}


COSTS = [["Costs"], ["Site", "Rent", "Wages"], ["Ulm", 120.5, 310.25], ["Jena", 98.75, 287.5]]
STAFF = [["Staff"], ["Office", "Clerks", "Guards"], ["North", 4, 2], ["South", 6, 1]]
LONG = [["Trips"], ["Car", "Miles", "Hours"], *([f"Van {n}", 100 + n, n / 4] for n in range(9))]


@pytest.mark.parametrize("make", [book, ods])
@pytest.mark.parametrize("blank", [0, 1, 2])
def test_tables_below_each_other_beside_a_longer_one(tmp_path, make, blank):
    path = tmp_path / ("t.xlsx" if make is book else "t.ods")
    stack = [*COSTS, *[[]] * blank, *STAFF]
    lower = f"{5 + blank}", f"{8 + blank}"
    for rows, columns in ((beside(LONG, stack), "EG"), (beside(stack, LONG), "AC")):
        doc = make(path, rows)
        a, b = columns
        tables = {t["range"]: t for t in doc.tables}
        assert set(tables) == {
            "A1:C11" if a == "E" else "E1:G11",
            f"{a}1:{b}4",
            f"{a}{lower[0]}:{b}{lower[1]}",
        }
        upper, below = tables[f"{a}1:{b}4"], tables[f"{a}{lower[0]}:{b}{lower[1]}"]
        assert (upper["headers"], upper["header_rows"]) == (["Site", "Rent", "Wages"], [2])
        assert (below["headers"], below["header_rows"]) == (["Office", "Clerks", "Guards"], [2])
        # Each table comes whole before the next one, those of one part from the top
        words = [doc.content.index(word) for word in ("Costs", "Jena", "Staff", "South")]
        assert words == sorted(words) and not words[0] < doc.content.index("Van 5") < words[-1]
        said = [(b["source"].get("row"), doc.content[b["start"] : b["end"]]) for b in doc.blocks]
        cited = [row for row, text in said if "Clerks" in text or "South" in text]
        assert cited == [6 + blank, 8 + blank]


def test_a_part_beside_another_stays_whole_where_a_sheet_of_its_own_would(tmp_path):
    # One blank row inside a table, a hidden row, and remarks in a single column
    path = tmp_path / "t.xlsx"
    groups = [
        ["Site", "Rent", "Wages"],
        ["Ulm", 1.5, 2.5],
        ["Jena", 3.5, 4.5],
        [],
        ["Trier", 5.5, 6.5],
        ["Celle", 7.5, 8.5],
    ]
    assert ranges(book(path, beside(LONG, groups))) == ["A1:C11", "E1:G6"]
    assert ranges(book(path, beside(LONG, [*groups[:3], ["LEAK", 0, 0], *groups[4:]]), hide_rows=[4])) == [
        "A1:C11",
        "E1:G6",
    ]
    # Blank rows between names and their values, and between values without names
    apart = [["Site", "Rent", "Wages"], [], [], ["Ulm", 1.5, 2.5], [], [], ["Jena", 3.5, 4.5]]
    (_, table) = book(path, beside(LONG, apart)).tables
    assert (table["range"], table["headers"]) == ("E1:G7", ["Site", "Rent", "Wages"])
    # Words below names, which another blank row keeps apart
    words = [
        ["Ulm", "Jena", "Trier"],
        ["ULM", "JEN", "TRI"],
        [],
        ["open", "shut", "now open"],
        ["no", "yes", "no"],
    ]
    assert ranges(book(path, beside(LONG, words))) == ["A1:C11", "E1:G5"]
    remarks = [["Remarks"], [], ["late"], [], [], ["early"]]
    assert ranges(book(path, beside(LONG, remarks))) == ["A1:C11", "E1:E6"]


def test_merged_ranges_of_tables_below_each_other_stay_in_their_own(tmp_path):
    path = tmp_path / "t.xlsx"
    doc = book(
        path,
        beside(LONG, [*COSTS, [], *STAFF]),
        then=lambda wb, s: (s.merge_range("E6:G6", "Staff"), s.merge_range("E8:E9", "North")),
    )
    assert ranges(doc) == ["A1:C11", "E1:G4", "E6:G9"]
    spans = [
        (c["row"], c["column"], c["rowspan"], c["colspan"])
        for c in doc.tables[2]["cells"]
        if c["rowspan"] * c["colspan"] > 1
    ]
    assert spans == [(1, 1, 1, 3), (3, 1, 2, 1)]


@pytest.mark.parametrize("year", [int, str])
def test_a_second_row_of_names_that_comes_again_brings_the_row_above_it_along(tmp_path, year):
    names = ["Site", "Rent", "Wages", "Fuel"]
    above, again = (["", year(n), "", year(n)] for n in (2023, 2024))
    doc = book(tmp_path / "t.xlsx", below(again, names, top=(above, names)))
    assert ranges(doc) == ["A1:D5", "A6:D9"]
    for table, n in zip(doc.tables, (2023, 2024), strict=True):
        assert table["header_rows"] == [1, 2]
        assert table["headers"] == ["Site", f"{n} / Rent", "Wages", f"{n} / Fuel"]


@pytest.mark.parametrize(
    ("top", "again", "cut"),
    [
        # The names stand below a line of a form
        (
            [["Level:", 22, "Month:", 3], ["Site", "Rent", "Wages", "Fuel"]],
            [["Site", "Clerks", "Wages", "Guards"]],
            5,
        ),
        (
            [["Entity:", "Ulm", "Month:", "May"], ["Site", "Rent", "Wages", "Fuel"]],
            [["Site", "Clerks", "Wages", "Guards"]],
            5,
        ),
        # A title has its number in a cell of its own
        (
            [["1.", "Costs"], ["Site", "Rent", "Wages", "Fuel"]],
            [["2.", "Staff"], ["Site", "Rent", "Men", "Women"]],
            5,
        ),
        # The last column says the same in every row, also beside the lines above the names
        (
            [
                *([f"Line {n}", "", "", "end of row"] for n in range(9)),
                ["Site", "Rent", "Wages", "end of row"],
            ],
            [["2019-20", "", "", "end of row"], ["Site", "Rent", "Wages", "end of row"]],
            13,
        ),
        (
            [["Costs", "", "", "end of row"], ["Site", "Rent", "Wages", "end of row"]],
            [["Staff", "", "", "end of row"], ["Office", "Clerks", "Guards", "end of row"]],
            5,
        ),
    ],
)
def test_lines_above_the_names_do_not_hide_them(tmp_path, top, again, cut):
    rows = below(*again, top=top)
    if top[-1][-1] == "end of row":
        rows = {n: [*row[:3], "end of row"] for n, row in rows.items()}
    doc = book(tmp_path / "t.xlsx", rows)
    assert ranges(doc) == [f"A1:D{cut}", f"A{cut + 1}:D{len(rows)}"]
    assert [name.split(" / ")[-1] for name in doc.tables[1]["headers"][1:]] == again[-1][1:]


@pytest.mark.parametrize(
    "rows",
    [
        # Marks and remarks in place of the values of a row
        [["Worms", "n/a", "n/a", "n/a"]],
        [["Worms", "c", "x", "c"]],
        [["Worms", "-", "..", "*"]],
        [["Worms", "closed", "not yet known", "see note"]],
        [["Worms", "closed", "not yet known", "see note"], ["Bonn", "sold", "moved", "let"]],
        # The same below the title of a group
        [["Closed sites"], ["Worms", "n/a", "n/a", "n/a"]],
        # A title alone, a line of text, and years below a title that belong to a label
        [["Closed sites"]],
        [["Source: survey", "of the sites"]],
        [["Closed sites"], ["Opened", 1999, 2005, 2011]],
        # The header again, as on the next printed page
        [["Site", "Rent", "Wages", "Fuel"]],
        [["", "", "", "page 2"], ["Site", "Rent", "Wages", "Fuel"], ["Worms", "-", "-", "-"]],
    ],
)
def test_words_in_place_of_values_begin_no_table(tmp_path, rows):
    path = tmp_path / "t.xlsx"
    doc = book(path, below(*rows))
    assert ranges(doc) == [f"A1:D{6 + len(rows)}"]
    assert doc.tables[0]["headers"] == ["Site", "Rent", "Wages", "Fuel"]
    # Nor in a passage that is long enough for several search units
    long = {
        n: row for n, row in enumerate([row for _ in range(30) for row in below(*rows, top=()).values()], 2)
    }
    doc = book(path, {1: ["Site", "Rent", "Wages", "Fuel"], **long})
    units = [u["excerpt"] for r in doctwill.ingest(str(path)) for c in r.chunks for u in c.units]
    assert len(units) > 3 and all("Wages" in text for text in units)


@pytest.mark.parametrize(
    ("top", "row", "again"),
    [
        (["Site", "Rent", "Wages", "Fuel"], ["Worms", "c", "x", "c"], ["Bonn", "c", "x", "c"]),
        (["", "Rent", "Wages", "Fuel"], ["Worms", "c", "x", "c"], ["Bonn", "c", "x", "c"]),
        (["Land", "Town", "Quarter", "Homes"], ["DE", "Ulm", "West", "n/a"], ["DE", "Ulm", "Mitte", "n/a"]),
        (["Site", "Code", "Class", "Open"], ["Worms", "0241", "1.1D", "No"], ["Bonn", "0241", "1.1D", "No"]),
    ],
)
def test_a_first_row_without_values_is_no_second_row_of_names(tmp_path, top, row, again):
    values = [[name, "Ulm", kind, 7.5 + n] for n, (name, kind) in enumerate(zip("DE", "FG", strict=True))]
    if top[1] in ("Rent", "Code"):
        values = [["Ulm", 120.5, 310.25, 7.5], ["Jena", 98.75, 287.5, 6.25]]
    if top[1] == "Code":
        values = [["Ulm", "0360", "1.1B", "Yes"], ["Jena", 33, 5.1, "No"]]
    rows = [top, row, *values, again, *values, again, *values]
    doc = book(tmp_path / "t.xlsx", dict(enumerate(rows, 1)))
    assert ranges(doc) == ["A1:D10"]


def test_words_in_every_second_row_begin_no_table(tmp_path):
    # Each year has its marks above its figures
    rows, marks = {}, ["Poor", "Fair", "Good", "Fair", "Fair", "Poor"]
    for n, mark in enumerate(marks):
        rows[2 * n + 1] = ["", "ABCDEF"[n], "Fair", mark]
        rows[2 * n + 2] = [2015 + n, 48.7 - n, 40 + n, 3.25 + n]
    assert ranges(book(tmp_path / "t.xlsx", rows)) == ["A1:D12"]


def test_a_header_with_a_row_of_numbers_begins_no_table_on_the_next_page(tmp_path):
    header = [
        ["", "Method", "ICP", "ICP", "XRF"],
        ["", "Element", "Au", "As", "Fe"],
        ["", "Limit", 0.5, 0.1, 0.01],
        ["Sample", "Part", "ppb", "ppm", "%"],
    ]
    data = [[f"S-{n}", "Bulk", n + 0.5, 2 * n, n / 8] for n in range(1, 13)]
    rows = [*header, *data[:6], *header, *data[6:]]
    doc = book(tmp_path / "t.xlsx", dict(enumerate(rows, 1)))
    assert ranges(doc) == ["A1:E20"]


def test_marks_in_place_of_numbers_that_are_stored_as_texts_begin_no_table(tmp_path):
    # The first row has marks as well, and only one column holds true numbers
    marks = {r: [label, "c", "c", "c", "c"] for r, label in ((1, "Asphalt"), (5, "Lamps"), (6, "Boilers"))}
    rows = {r: marks.get(r, [f"Paint {r}", 90.5 + r, *(f"{r}{k}.5" for k in range(3))]) for r in range(1, 10)}
    assert ranges(book(tmp_path / "t.xlsx", rows)) == ["A1:E9"]


def test_counts_with_their_share_below_the_names_are_no_names(tmp_path):
    rows = [
        ["", "England", "Wales"],
        ["Men treated", "5,864 [HES]", "284 [NPCA]"],
        ["Open", "724 (12%)", "59 (24%)"],
        ["Missing", "-", 41],
        ["Margins", "NPCA", "NPCA"],
        ["Negative", "1,979 (69%)", "155 (69%)"],
        ["Unknown", 2639, 59],
        ["Radiotherapy"],
        ["Men treated", "13,978 [RTDS]", "631 [NPCA]"],
        ["Primary", "12,156 (87%)", "580 (92%)"],
        ["Missing", 190, 1],
    ]
    assert ranges(book(tmp_path / "t.xlsx", dict(enumerate(rows, 1)))) == ["A1:C11"]


def test_a_title_that_every_page_repeats_begins_no_table(tmp_path):
    top = ["Costs"], ["Site", "Rent", "Wages", "Fuel"]
    assert ranges(book(tmp_path / "t.xlsx", below(*top, top=top))) == ["A1:D9"]


def test_a_first_remark_among_the_values_of_one_column_begins_no_table(tmp_path):
    rows = {n: row[:2] for n, row in below(["Closed sites"], ["Worms", "unknown"]).items()}
    assert ranges(book(tmp_path / "t.xlsx", rows)) == ["A1:B8"]
    # The number of an entry and one remark in its column of amounts
    rows = {n: [f"{n}.", *row] for n, row in below(["Worms", "9.73 per m2"]).items()}
    assert ranges(book(tmp_path / "u.xlsx", rows)) == ["A1:E7"]


def test_dates_that_two_rows_share_are_no_names(tmp_path):
    day = dt.date(2014, 4, 1)
    rows = {
        1: ["Jo Moor", "Director", day, "Lunch"],
        2: ["Jo Moor", "Director", day, "Dinner"],
        3: ["Jo Moor", "Director", dt.date(2014, 5, 2), "Drinks"],
        4: ["Al Rutnam", "Secretary", day, "Dinner"],
        5: ["Al Rutnam", "Secretary", day, "Lunch"],
    }
    assert ranges(book(tmp_path / "t.xlsx", rows)) == ["A1:D5"]


def test_a_merge_that_reaches_into_the_next_table_keeps_both_together(tmp_path):
    rows = below(["Staff"], ["", "Clerks", "Drivers", "Guards"])
    assert ranges(book(tmp_path / "t.xlsx", rows)) == ["A1:D4", "A5:D8"]
    rows = {n: [None, *row] for n, row in rows.items()}
    doc = book(tmp_path / "u.xlsx", rows, then=lambda wb, s: s.merge_range("A2:A8", "North"))
    assert ranges(doc) == ["A1:E8"]


def test_numbers_that_count_up_over_the_columns_are_a_header(tmp_path):
    rows = {
        1: ["Plan", "April", "May", "Year 1", "2", "3"],
        2: ["Costs", "in EUR", "in EUR", 1, 2, 3],
        4: ["Staff"],
        5: ["Wages", 10, 11, 120, 130, 140],
        6: ["Travel", 3, 2, 25, 30, 35],
    }
    assert ranges(book(tmp_path / "t.xlsx", rows)) == ["A1:F6"]


def test_a_header_can_continue_after_a_blank_row(tmp_path):
    rows = {
        1: [None, None, "Metals", "Solvents", "Oils"],
        2: [None, None, "mg/l", "ug/l", "mg/kg"],
        4: ["Site", "Round"],
        5: ["North", "A", 1.5, 2.5, 3.5],
        6: ["South", "B", 4.5, 5.5, 6.5],
    }
    doc = book(tmp_path / "t.xlsx", rows)
    assert ranges(doc) == ["A1:E6"]
    # Both name the same column, so the second header starts a table
    rows[4] = ["Site", "Round", "Lead"]
    doc = book(tmp_path / "u.xlsx", rows)
    assert len(doc.tables) == 2


# ---------------------------------------------------------------- hidden rows and columns


def test_filtered_rows_do_not_split_a_table(tmp_path):
    rows = {1: ["Item", "Sum"]} | {n: [f"item-{n}", 7000 + n] for n in range(2, 12)}
    doc = book(tmp_path / "t.xlsx", rows, hide_rows=(3, 4, 5, 8))
    assert ranges(doc) == ["A1:B11"]
    assert doc.tables[0]["rows"] == 7
    assert [c for (_, c) in sorted(cells(doc).items()) if c.startswith("item")] == [
        "item-2",
        "item-6",
        "item-7",
        "item-9",
        "item-10",
        "item-11",
    ]
    assert not any(f"700{n}" in doc.content for n in (3, 4, 5, 8))
    sources = [b["source"]["row"] for b in doc.blocks if b["source"].get("row")]
    assert sources == [1, 2, 6, 7, 9, 10, 11]


def test_empty_hidden_rows_separate_a_table_with_names_of_its_own(tmp_path):
    rows = {1: ["Item", "Sum"], 2: ["a", 3000], 5: ["Team", "Score"], 6: ["b", 4000]}
    doc = book(tmp_path / "t.xlsx", rows, hide_rows=(3, 4))
    assert ranges(doc) == ["A1:B2", "A5:B6"]


def test_hidden_columns_with_data_do_not_split_a_table(tmp_path):
    rows = {n: [f"item-{n}", 8000 + n, 9000 + n, n * 2.5] for n in range(1, 6)}
    doc = book(tmp_path / "t.xlsx", rows, hide_columns="BC")
    (table,) = doc.tables
    assert (table["range"], table["rows"], table["columns"]) == ("A1:D5", 5, 2)
    assert "800" not in doc.content and "900" not in doc.content
    assert cells(doc)[3, 2] == "7.5"
    # Without data it does not show either, so that both columns stand side by side.
    for n, row in rows.items():
        row[2:] = [None, f"other-{n}" if n < 4 else None]
    doc = book(tmp_path / "u.xlsx", rows, hide_columns="BC")
    assert ranges(doc) == ["A1:D5"]
    assert cells(doc)[3, 2] == "other-3"
    # An empty column that a person sees is the gap between two lists.
    doc = book(tmp_path / "v.xlsx", rows, hide_columns="B")
    assert ranges(doc) == ["A1:A5", "D1:D3"]


def test_merges_count_only_what_shows(tmp_path):
    def merge(wb, s):
        s.merge_range("A1:E1", "Title")
        s.merge_range("A2:A6", "Group")
        s.merge_range("C7:E7", "from a hidden column on")

    rows = {n: [None, f"b{n}", f"c{n}", f"d{n}", f"e{n}"] for n in range(2, 7)} | {7: ["end"]}
    doc = book(tmp_path / "t.xlsx", rows, hide_rows=(4,), hide_columns="C", then=merge)
    (table,) = doc.tables
    assert (table["range"], table["rows"], table["columns"]) == ("A1:E7", 6, 4)
    assert table["merges"] == [
        {"row": 1, "column": 1, "rowspan": 1, "colspan": 4},
        {"row": 2, "column": 1, "rowspan": 4, "colspan": 1},
        {"row": 6, "column": 3, "rowspan": 1, "colspan": 2},
    ]
    assert "c2" not in doc.content and "b4" not in doc.content
    assert cells(doc)[2, 3] == "d2" and cells(doc)[6, 3] == "from a hidden column on"


# ---------------------------------------------------------------- tables beside each other


def test_tables_side_by_side_keep_their_own_rows(tmp_path):
    rows = {n: [f"k{n}", n + 0.5, None, None, None] for n in range(1, 41)}
    rows[3][3:] = ["Code", "Name"]
    rows[4][3:] = ["x", "metre"]
    doc = book(tmp_path / "t.xlsx", rows)
    assert ranges(doc) == ["A1:B40", "D3:E4"]
    assert doc.tables[1]["headers"] == ["Code", "Name"]
    assert "|  |  |" not in doc.content


@pytest.mark.parametrize(
    ("rows", "range"),
    [
        # Labels, two empty columns and the values that belong to them
        (
            {1: ["Group", None, None, "Cases"]} | {n: [f"g{n}", None, None, n * 7.5] for n in range(2, 8)},
            "A1:D7",
        ),
        # A label, a value and a share, each after an empty column. Some rows have no value.
        (
            {
                1: ["Payer", None, "Days", None, "Share"],
                2: ["North", None, 310, None, 0.31],
                3: ["South", None, 190, None, 0.19],
                4: ["Groups"],
                5: ["West", None, 500, None, 0.5],
                6: [None, None, 1000, None, 1],
            },
            "A1:E6",
        ),
        # Years head the columns on both sides of the empty one
        (
            {
                1: ["Region", 2019, 2020, None, 2019, 2020],
                2: ["North", 10.5, 11.5, None, 3.5, 4.5],
                3: ["South", 12.5, 13.5, None, 5.5, 6.5],
            },
            "A1:F3",
        ),
        # A note in a few rows, and a mark for what is missing
        (
            {1: ["Item", "Plan", None, "Actual", "Remark"]}
            | {n: [f"i{n}", n + 0.5, None, n * 3.5, "late" if n == 3 else None] for n in range(2, 14)}
            | {14: ["i14", 4.5, None, "n/a", None]},
            "A1:E14",
        ),
        # A single column that fills the same rows, such as the settings of a filter
        (
            {
                1: ["Type", None, "(All)"],
                2: ["County", None, "(All)"],
                3: ["Beds", None, "100-199"],
                4: ["Owner", None, "(All)"],
                5: ["Teaching", None, "(All)"],
            },
            "A1:C5",
        ),
        (
            {
                1: ["Region", None, "Homes by region", None, None, "Sheet 1"],
                3: ["County", None, "Homes by county", None, None, "Sheet 2"],
                4: ["Town", None, "Homes by town", None, None, "Sheet 3"],
            },
            "A1:F4",
        ),
        # The fields of a form
        ({1: ["First name:", None, None, "Ada"], 2: ["Town:", None, None, "Oslo"]}, "A1:D2"),
        # Dates can be values too, and so can numbers that are stored as text
        ({1: ["Start", None, dt.date(2024, 5, 1)], 2: ["End", None, dt.date(2024, 9, 1)]}, "A1:C2"),
        ({1: ["Month", None, "Sold"], 2: ["May", None, "1,205"], 3: ["June", None, "-"]}, "A1:C3"),
    ],
)
def test_values_keep_their_labels_over_empty_columns(tmp_path, rows, range):
    doc = book(tmp_path / "t.xlsx", rows)
    assert ranges(doc) == [range]
    # The empty columns stay, so that a position still leads to the cell
    expected = {(r, c) for r, row in rows.items() for c, v in enumerate(row, 1) if v is not None}
    assert set(cells(doc)) == expected


@pytest.mark.parametrize(
    "rows",
    [
        # Both have labels
        {n: [f"k{n}", n + 0.5, None, f"m{n}", n + 0.25] for n in range(1, 9)},
        {n: [f"k{n}", n + 0.5, None, dt.date(2024, 1, n), n + 0.25] for n in range(1, 9)},
        # A numbered list
        {1: ["Team", "Points", None, "No", "Player"]}
        | {n: [f"t{n}", n * 3.5, None, n - 1, f"p{n}"] for n in range(2, 9)},
        # A list of years beside a list of names
        {1: ["Name", None, "Year"]} | {n: [f"n{n}", None, 2000 + n] for n in range(2, 12)} | {12: ["n12"]},
        # The same groups on both sides
        {1: ["Area", "Site", None, "Area", "Site"]}
        | {n: ["North", f"a{n}", None, "South", f"b{n}"] for n in range(2, 9)},
        # A small summary beside a long table
        {n: [f"k{n}", n + 0.5] for n in range(1, 40)}
        | {n: [f"k{n}", n + 0.5, None, n * 1.25, n * 2.25] for n in range(3, 9)},
        # Two lists of names
        {n: [f"k{n}", None, f"m{n}" if n < 7 else None] for n in range(1, 9)},
        # A remark beside a long list
        {n: [f"k{n}", *([None, "see below"] if n == 2 else [])] for n in range(1, 6)},
        # Numbers on both sides
        {n: [n * 1.5, None, n * 2.5, n * 3.5] for n in range(1, 9)},
        # Far away
        {n: [f"k{n}", *[None] * 8, n + 0.5] for n in range(1, 9)},
    ],
)
def test_tables_with_labels_of_their_own_stay_apart(tmp_path, rows):
    assert len(book(tmp_path / "t.xlsx", rows).tables) == 2


def test_a_value_past_two_tables_belongs_to_the_nearer_one(tmp_path):
    rows = {n: [f"k{n}", n + 0.5, None, f"m{n}", n * 1.5, None, n * 2.5] for n in range(1, 9)}
    assert ranges(book(tmp_path / "t.xlsx", rows)) == ["A1:B8", "D1:G8"]


def test_wide_header_does_not_pad_narrow_rows(tmp_path):
    rows = {1: [f"c{n}" for n in range(3000)]} | {n: ["x", "y"] for n in range(3, 1200, 2)}
    doc = book(tmp_path / "t.xlsx", rows)
    assert len(doc.content) < 120_000


# ---------------------------------------------------------------- what is hidden


def replaced(data, part, change):
    """The package `data` with `change` applied to the text of one part."""
    import io
    import zipfile

    out = io.BytesIO()
    with (
        zipfile.ZipFile(io.BytesIO(data)) as source,
        zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as target,
    ):
        for item in source.infolist():
            content = source.read(item)
            target.writestr(item, change(content.decode()).encode() if item.filename == part else content)
    return out.getvalue()


def test_what_a_workbook_hides_is_counted_without_names_or_values(tmp_path):
    def more(wb, s):
        s.write("C1", 4711, wb.add_format({"num_format": ";;;"}))
        s.write("C2", 0, wb.add_format({"num_format": "0;-0;;@"}))
        s.write("C3", 7)
        for name in ("Secret", "Hidden too"):
            wb.add_worksheet(name).write("A1", "secret")
        wb.worksheets()[1].hide()
        wb.worksheets()[2].hide()

    rows = {1: ["Item", "Count", None, "Note"], 2: ["a", 1, None, "x"], 3: ["b", 2], 4: ["c", 3, None, "z"]}
    doc = book(tmp_path / "hidden.xlsx", rows, hide_rows=(3, 5), hide_columns="D", then=more)
    # Row 5 is empty: nothing is hidden in it.
    expected = {"sheets": 2, "rows": 1, "columns": 1, "cells": 2}
    assert doc.metadata["hidden_content"] == expected
    assert "secret" not in doc.content and "4711" not in doc.content and "Note" not in doc.content
    assert not doc.warnings
    (item,) = doctwill.ingest(tmp_path / "hidden.xlsx")
    assert item.status == "ok"
    # A workbook with macros is read the same way.
    data = (tmp_path / "hidden.xlsx").read_bytes()
    macros = replaced(
        data,
        "[Content_Types].xml",
        lambda x: x.replace(
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
            "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
        ),
    )
    assert doctwill.load_bytes("hidden.xlsm", macros).metadata["hidden_content"] == expected
    # Nothing hidden, no field.
    assert "hidden_content" not in book(tmp_path / "plain.xlsx", rows).metadata


@pytest.mark.parametrize("make", [book, ods])
def test_an_empty_row_beside_a_name_that_reaches_down_parts_no_header(tmp_path, make):
    path = tmp_path / ("t.xlsx" if make is book else "t.ods")
    rows = {
        1: ["Year", "Total", None, None, "Sex"],
        3: [None, "All", "Done", "Tried", "Men", "Women"],
        **{4 + n: [f"{2014 + n}.", 1517 + n, 683 + n, 834 + n, 996 + n, 521 + n] for n in range(6)},
    }
    ranges = ["A1:A3", "B1:D1", "E1:F1"]
    if make is book:
        merge = [(r, rows[1]["ABCDEF".index(r[0])]) for r in ranges]
        doc = make(path, rows, then=lambda wb, s: [s.merge_range(*m) for m in merge])
    else:
        doc = make(path, rows, merged=ranges)
    (table,) = doc.tables
    names = ["Year", "Total / All", "Total / Done", "Total / Tried", "Sex / Men", "Sex / Women"]
    assert (table["headers"], table["header_rows"]) == (names, [1, 2, 3])


@pytest.mark.parametrize("make", [book, ods])
@pytest.mark.parametrize(
    "names",
    [
        # More than a number, and the mark of a note behind a year
        ["under 15", "15 - 64", "65+"],
        ["0-17", "18-64", "65 +"],
        ["2020", "2021", "2022.1)"],
    ],
)
def test_digits_with_a_sign_of_words_name_columns(tmp_path, make, names):
    path = tmp_path / ("t.xlsx" if make is book else "t.ods")
    doc = make(path, {1: ["Region", *names], 2: ["North", 120, 340, 55], 3: ["South", 98, 310, 47]})
    (table,) = doc.tables
    assert (table["headers"], table["header_rows"]) == (["Region", *names], [1])


@pytest.mark.parametrize("make", [book, ods])
@pytest.mark.parametrize(
    "form",
    [
        ["Entity:", "Ulm council", "Level:", 22],
        ["Level:", 22, "Period:", "2025-12"],
        ["Level:", 22, "Month:", 3],
    ],
)
def test_a_line_of_a_form_above_the_names_is_no_header(tmp_path, make, form):
    path = tmp_path / ("t.xlsx" if make is book else "t.ods")
    names, data = ["Site", "Code", "Rent", "Wages"], [["Ulm", 61, 120.5, 310.25], ["Jena", 62, 98.75, 287.5]]
    for rows, header in (
        ([form, names, *data], 2),
        ([form, ["Costs of the sites"], names, *data], 3),
        ([["Report"], form, form[:2], names, *data], 4),
    ):
        # The line of the form can be a table of its own
        table = make(path, dict(enumerate(rows, 1))).tables[-1]
        top = int(table["range"].split(":")[0].strip("ABCD"))
        assert (table["headers"], [top + row - 1 for row in table["header_rows"]]) == (names, [header])
    # A row of data with labels of its own above another header is data
    (table,) = make(path, dict(enumerate([["Ulm", 22, "Jena", 3], ["Bonn", 5, "Trier", 4]], 1))).tables
    assert table["header_rows"] == []


@pytest.mark.parametrize("make", [book, ods])
def test_a_line_of_a_form_that_nobody_has_filled_in_is_no_header(tmp_path, make):
    path = tmp_path / ("t.xlsx" if make is book else "t.ods")
    names, form = ["Site", "Code", "Rent", "Wages", "Fuel"], ["Entity:", None, "Level:", None, "Period:"]
    data = [["Ulm", 61, 120.5, 310.25, 7.5], ["Jena", 62, 98.75, 287.5, 8.25]]
    (table,) = make(path, dict(enumerate([form, ["Costs of the sites"], names, *data], 1))).tables
    assert (table["headers"], table["header_rows"]) == (names, [3])
    # Names with a colon side by side are names
    names = [f"{name}:" for name in names]
    (table,) = make(path, dict(enumerate([names, *data], 1))).tables
    assert (table["headers"], table["header_rows"]) == (names, [1])


@pytest.mark.parametrize("make", [book, ods])
def test_a_colon_with_names_below_it_is_no_form(tmp_path, make):
    # `of whom:` stands above the second column of each pair
    path = tmp_path / ("t.xlsx" if make is book else "t.ods")
    rows = [
        [None, None, "Start of 2018", None, "End of 2018", None],
        ["Country", None, None, "of whom:", None, "of whom:"],
        ["of", None, None, "under", None, "under"],
        ["asylum", "Origin", "Total", "age", "Total", "age"],
        *([f"Land {n}", f"Ort {n}", 448 + n, 120 + n, 489 + n, 218 + n] for n in range(6)),
    ]
    (table,) = make(path, dict(enumerate(rows, 1))).tables
    assert table["header_rows"] == [1, 2, 3, 4]
    assert "Start of 2018" in table["headers"][2] and "of whom:" in table["headers"][3]


def numbered(rows):
    return dict(enumerate(rows, 1))


@pytest.mark.parametrize("make", [book, ods])
@pytest.mark.parametrize("blank", [2, 3])
def test_names_some_blank_rows_above_their_values_are_their_header(tmp_path, make, blank):
    values = [["Ulm", 1.5, 2.5], ["Jena", 3.5, 4.5], ["Trier", 5.5, 6.5]]
    path = tmp_path / ("t.xlsx" if make is book else "t.ods")
    (table,) = make(path, numbered([["Site", "Rent", "Wages"], *[[]] * blank, *values])).tables
    assert (table["headers"], table["header_rows"]) == (["Site", "Rent", "Wages"], [1])
    assert table["range"] == f"A1:C{4 + blank}"
    for apart in (
        # A column of values without a name, a single column of values, and a list of words
        [["Site", "Rent"], *[[]] * blank, *values],
        [["Site", "Rent"], *[[]] * blank, *[row[:2] for row in values]],
        [*[["Ada Lin", "Ulm", f"Street {i}"] for i in range(7)], *[[]] * blank, *values],
        # Values that have names of their own
        [["Site", "Plan", "Actual"], *[[]] * blank, ["Site", "Rent", "Wages"], *values],
        # Marks in place of numbers, and numbers that are stored as texts
        [["Celle", "*", "*"], *[[]] * blank, *values],
        [["Celle", "41", "42"], *[[]] * blank, *values],
    ):
        assert len(make(path, numbered(apart)).tables) == 2


@pytest.mark.parametrize("kind", ["xlsx", "xlsm", "ods"])
def test_a_form_as_wide_as_the_table_below_it_does_not_name_its_columns(tmp_path, kind):
    path = tmp_path / f"t.{kind}"
    make = ods if kind == "ods" else book
    names = ["Member", "Event", "Attempts", "Points"]
    rows = {
        1: ["Club", "Season", "Year", "Coach"],
        2: ["Lind", "Autumn", 2024, "Nora"],
        3: ["Scores"],
        4: names,
        5: ["Luz", "Relay", 6, 17],
        6: ["Hal", "Sprint", 4, 32],
    }
    doc = make(path, rows)
    assert doc.tables[-1]["headers"] == names
    (item,) = doctwill.ingest(path)
    text = "\n".join(c["text"] for c in item.chunks)
    separator = " |\n| --- | --- | --- | --- |\n| " if kind == "ods" else "\n"
    assert f"Member | Event | Attempts | Points{separator}Luz | Relay | 6 | 17" in text
    assert "Club: Scores" not in text
    assert all(text.count(word) == 1 for word in ("Lind", "Nora", "Scores"))


def test_a_section_of_the_same_table_keeps_its_names(tmp_path):
    names = ["Member", "Event", "Attempts", "Points"]
    rows = {
        1: names,
        2: ["Luz", "Relay", 6, 17],
        3: ["Finals"],
        4: names,
        5: ["Jud", "Relay", 4, 21],
        6: ["Ian", "Sprint", 3, 52],
    }
    doc = book(tmp_path / "t.xlsx", rows)
    assert doc.tables[0]["header_rows"] == [1] and doc.tables[0]["headers"] == names


@pytest.mark.parametrize("kind", ["xlsx", "xlsm"])
@pytest.mark.parametrize("label_first", [True, False])
def test_two_unstyled_columns_keep_a_shared_header_across_groups(tmp_path, kind, label_first):
    rows = {
        1: ["Site", "Volume"],
        2: ["Mill", 53],
        3: ["Dock", 19],
        7: ["Bridge", 22],
        8: ["Ferry", 36],
        13: ["Park", 31],
        14: ["Field", 12],
    }
    if not label_first:
        rows = {r: v[::-1] for r, v in rows.items()}
    path = tmp_path / f"groups.{kind}"
    doc = book(path, rows)
    assert len(doc.tables) == 3 and all(t["headers"] == rows[1] for t in doc.tables)
    (item,) = doctwill.ingest(path)
    areas = {e["table"]: e.get("header_rows") for p in item.chunks for e in p["evidence"] if "table" in e}
    assert areas == {"A1:B3": [1], "A7:B8": [1], "A13:B14": [1]}
    text = "\n".join(c["text"] for c in item.chunks)
    assert text.count(" | ".join(rows[1])) == 3
    assert all(" | ".join(map(str, row)) in text for row in rows.values())


@pytest.mark.parametrize("first", [["Site:", "Dock"], ["Region", "West"]])
def test_another_form_below_a_pair_does_not_supply_evidence_of_column_names(tmp_path, first):
    rows = {
        1: first,
        2: ["Rent", 28],
        3: ["Fuel", 16],
        7: ["Office", "East"],
        8: ["Cost", 85],
        9: ["Share", 17],
    }
    path = tmp_path / "pairs.xlsx"
    book(path, rows)
    (item,) = doctwill.ingest(path)
    text = "\n".join(c["text"] for c in item.chunks)
    assert "Rent: 28" in text and "Fuel: 16" in text and "Cost: 85" in text


@pytest.mark.parametrize("empty", [1, 2, 3])
def test_empty_middle_columns_do_not_shorten_the_span_of_a_continuation(tmp_path, empty):
    names = ["Gauge", *(f"Trial {i}" for i in range(empty)), "Average"]
    rows = {
        1: names,
        2: ["A", *range(21, 22 + empty)],
        3: ["B", *range(41, 42 + empty)],
        7: ["C", *[None] * empty, 73],
        8: ["D", *[None] * empty, 81],
    }
    path = tmp_path / "sparse.xlsx"
    first, last = book(path, rows).tables
    assert (first["headers"], last["header_table"]) == (names, 0)
    (item,) = doctwill.ingest(path)
    text = "\n".join(c["text"] for c in item.chunks)
    assert "Gauge | Average\nC | 73\nD | 81" in text
    fields = {
        cell["cell"]: cell.get("field") for c in item.chunks for cell in c.get("data", {}).get("cells", [])
    }
    assert fields[writer.utility.xl_rowcol_to_cell(6, empty + 1)] == "Average"


def test_a_narrower_table_that_ends_inside_the_previous_header_keeps_its_own_values(tmp_path):
    path = tmp_path / "narrow.xlsx"
    rows = {
        1: ["Gauge", "Low", "High", "Mean"],
        2: ["A", 2, 6, 4],
        3: ["B", 3, 7, 5],
        7: ["C", None, 13],
        8: ["D", None, 16],
    }
    assert "header_table" not in book(path, rows).tables[-1]
    (item,) = doctwill.ingest(path)
    assert all(
        not e.get("header_rows") for c in item.chunks for e in c["evidence"] if e.get("table") == "A7:C8"
    )


@pytest.mark.parametrize(
    "below",
    [
        {7: ["Rate", None, 24]},
        {7: ["East", None, 52], 8: [None, None, 7]},
        {7: ["Cost:", None, 34], 8: ["Rate:", None, 7]},
    ],
)
def test_matching_edges_alone_do_not_make_a_sparse_form_a_continuation(tmp_path, below):
    rows = {1: ["Station", "Usage", "Amount"], 2: ["North", 3, 6], 3: ["South", 4, 7]}
    path = tmp_path / "fields.xlsx"
    book(path, rows | below)
    (item,) = doctwill.ingest(path)
    assert not any(
        e.get("header_rows") == [1]
        for c in item.chunks
        for e in c["evidence"]
        if e.get("table", "").startswith("A7:")
    )


def continuation_book(path, rows):
    def macros(workbook, sheet):
        if path.suffix == ".xlsm":
            import io

            from test_macro_passages import project

            workbook.add_vba_project(io.BytesIO(project("Sub Show()\r\nEnd Sub")), is_stream=True)

    return book(path, rows, then=macros)


@pytest.mark.parametrize("kind", ["xlsx", "xlsm", "xls", "ods"])
def test_one_data_row_can_confirm_detached_names_across_a_title(tmp_path, kind):
    names = ["District", "Filed", "Paid"]
    path = tmp_path / f"requests.{kind}"
    rows = {
        1: names,
        3: ["(a) Current"],
        5: ["Port", 1240, 380],
        7: ["(b) Deferred"],
        9: ["Pier", 218, 99],
    }
    if kind == "xls":
        from test_framed_rows import xls

        values = [rows.get(n, []) for n in range(1, 10)]
        xls(path, [row + [None] * (3 - len(row)) for row in values], [[], [], []], ())
        doc = doctwill.load(path)
    else:
        doc = (ods if kind == "ods" else continuation_book)(path, rows)
    first, title, current, later, deferred = doc.tables
    assert first["headers"] == names
    assert "header_table" not in title and "header_table" not in later
    for table in current, deferred:
        assert table["header_table"] == 0 and table["headers"] == names and table["header_rows"] == []
    (item,) = doctwill.ingest(path)
    text = "\n".join(c["text"] for c in item.chunks)
    for label, value in (("Current", "Port"), ("Deferred", "Pier")):
        section = text.split(label, 1)[1].split(value, 1)[0]
        assert "District | Filed | Paid" in section
    assert text.count("Port | 1240 | 380") == text.count("Pier | 218 | 99") == 1


@pytest.mark.parametrize(
    ("names", "values"),
    [
        (["District", "Filed"], ["Branch", 13]),
        (["District", "Filed", "Paid"], ["Branch", None, 13]),
        (["District", "Filed", "Paid"], ["Branch", "approved", 13]),
        (["District", "Filed", "Paid"], ["Branch", 2025, 2026]),
        (["District:", "Filed:", "Paid:"], ["Branch", 8, 13]),
        (["District", "Filed", "Paid", "Fee"], ["Branch", 8, 13]),
    ],
)
def test_one_row_cannot_borrow_ambiguous_or_incomplete_names(tmp_path, names, values):
    path = tmp_path / "form.xlsx"
    doc = book(path, {1: names, 3: ["Details"], 5: values})
    assert "header_table" not in doc.tables[-1]


@pytest.mark.parametrize("kind", ["xlsx", "xlsm"])
def test_adjacent_sparse_continuations_can_confirm_the_missing_middle_columns(tmp_path, kind):
    rows = {
        1: ["Station", "Base", "Peak"],
        2: ["East", 4, 8],
        3: ["West", 5, 10],
        8: ["North", None, 25],
        13: ["South", None, 27],
    }
    path = tmp_path / f"readings.{kind}"
    doc = continuation_book(path, rows)
    assert [t.get("header_table") for t in doc.tables] == [None, 0, 0]
    (result,) = doctwill.ingest(path)
    cells = {cell["cell"]: cell for p in result.chunks for cell in p.get("data", {}).get("cells", [])}
    assert [cells[key].get("field") for key in ("C8", "C13")] == ["Peak", "Peak"]
    refs = {e["table"]: e.get("header_rows") for p in result.chunks for e in p["evidence"] if "table" in e}
    assert refs["A8:C8"] == refs["A13:C13"] == [1]


@pytest.mark.parametrize("kind", ["xlsx", "xlsm"])
def test_repeated_form_keys_do_not_supply_evidence_for_a_sparse_continuation(tmp_path, kind):
    rows = {
        1: ["Station", "Base", "Peak"],
        2: ["East", 4, 8],
        3: ["West", 5, 10],
        8: ["Cost:", None, 25],
        13: ["Rate:", None, 27],
    }
    path = tmp_path / f"form.{kind}"
    continuation_book(path, rows)
    (result,) = doctwill.ingest(path)
    for packet in result.chunks:
        for cell in packet.get("data", {}).get("cells", []):
            if cell["cell"] in ("C8", "C13"):
                assert cell.get("field") != "Peak"


@pytest.mark.parametrize("offset", [0, 9])
@pytest.mark.parametrize("tall", [False, True])
@pytest.mark.parametrize("wide", [False, True])
@pytest.mark.parametrize("backwards", [False, True])
def test_separated_rows_confirm_two_plain_column_names(tmp_path, offset, tall, wide, backwards):
    rows = {1: ["Station", "Tons"], 2: ["Mill", 17], 8: ["Dock", 24]}
    if tall:
        rows[3] = ["Gate", 11]
    if wide:
        rows[9] = ["Bridge", 16]
    rows = {i + offset: (row[::-1] if backwards else row) for i, row in rows.items()}
    path = tmp_path / "sites.xlsx"
    doc = book(path, rows)
    assert doc.tables[-1].get("header_table") == 0
    (item,) = doctwill.ingest(path)
    table = doc.tables[-1]["range"]
    evidence = [e for p in item.chunks for e in p["evidence"] if e.get("table") == table]
    assert evidence and all(e.get("header_rows") == [1 + offset] for e in evidence)
    address = ("A" if backwards else "B") + str(8 + offset)
    cells = [c for p in item.chunks for c in p.get("data", {}).get("cells", []) if c["cell"] == address]
    assert cells and all(c.get("field") == "Tons" for c in cells)


@pytest.mark.parametrize("extra", [1, 2, 4])
@pytest.mark.parametrize("offset", [0, 7])
def test_one_sparse_row_after_several_matching_data_rows(tmp_path, extra, offset):
    headings = ["Station", *[f"Trial {i}" for i in range(extra)], "Peak"]
    rows = {
        1: headings,
        2: ["Port 21", *range(11, 11 + extra), 38],
        3: ["Port 22", *range(12, 12 + extra), 41],
        9: ["Port 23", *[None] * extra, 32],
    }
    path = tmp_path / "seasons.xlsx"
    doc = book(path, {r + offset: v for r, v in rows.items()})
    assert doc.tables[-1]["headers"] == headings
    (indexed,) = doctwill.ingest(path)
    addr = writer.utility.xl_rowcol_to_cell(8 + offset, extra + 1)
    cell = next(c for p in indexed.chunks for c in p.get("data", {}).get("cells", []) if c["cell"] == addr)
    assert cell.get("field") == "Peak"
    assert any(
        e.get("table") == doc.tables[-1]["range"] and e.get("header_rows") == [1 + offset]
        for p in indexed.chunks
        for e in p["evidence"]
    )


@pytest.mark.parametrize("label", ["Units:", "Office：", "North"])
def test_a_field_or_repeated_key_is_no_independent_continuation(tmp_path, label):
    path = tmp_path / "filled.xlsx"
    rows = {1: ["Office", "Rate"], 2: ["North", 15], 7: [label, 19]}
    book(path, rows)
    (item,) = doctwill.ingest(path)
    assert not any(
        e.get("table") == "A7:B7" and e.get("header_rows") for p in item.chunks for e in p["evidence"]
    )


@pytest.mark.parametrize("label", ["Port 22", "Port 24", "Cost 23", "Separate", "Port: 23"])
def test_an_independent_sparse_field_keeps_its_own_label(tmp_path, label):
    path = tmp_path / "seasons.xlsx"
    book(
        path,
        {1: ["Station", "Low", "Peak"], 2: ["Port 21", 11, 38], 3: ["Port 22", 12, 41], 9: [label, None, 32]},
    )
    (indexed,) = doctwill.ingest(path)
    assert not any(
        e.get("table") == "A9:C9" and e.get("header_rows") == [1]
        for p in indexed.chunks
        for e in p["evidence"]
    )


@pytest.mark.parametrize("value", [2026, "Pending", dt.date(2026, 4, 24)])
def test_one_sparse_line_with_another_kind_of_value_keeps_its_own_meaning(tmp_path, value):
    path = tmp_path / "choices.xlsx"
    rows = {1: ["Office", "Low", "High"], 2: ["North", 15, 18], 3: ["West", 12, 16], 7: ["East", None, value]}
    book(path, rows)
    (item,) = doctwill.ingest(path)
    assert not any(
        e.get("table") == "A7:C7" and e.get("header_rows") == [1] for p in item.chunks for e in p["evidence"]
    )


@pytest.mark.parametrize("side_at", [1, 4])
@pytest.mark.parametrize("backwards", [True, False])
@pytest.mark.parametrize("width", [2, 3])
def test_a_second_table_to_the_side_does_not_separate_the_earlier_pair(tmp_path, side_at, backwards, width):
    def side(_book, sheet):
        for i, line in enumerate([["City", "Totals", "Change"], ["Valley", 298, 33], ["Town", 77, 5]]):
            sheet.write_row(side_at + i - 1, 6, line[:width])

    path = tmp_path / "several.xlsx"
    rows = {1: ["Station", "Tons"], 2: ["Mill", 17], 8: ["Dock", 24]}
    doc = book(path, {r: (v[::-1] if backwards else v) for r, v in rows.items()}, then=side)
    target = next(t for t in doc.tables if t["range"] == "A8:B8")
    assert doc.tables[target["header_table"]]["range"] == "A1:B2"
    (result,) = doctwill.ingest(path)
    evidence = [e for p in result.chunks for e in p["evidence"] if e.get("table") == "A8:B8"]
    assert evidence and all(e.get("header_rows") == [1] for e in evidence)
    where = "A8" if backwards else "B8"
    assert any(
        c["cell"] == where and c.get("field") == "Tons"
        for p in result.chunks
        for c in p.get("data", {}).get("cells", [])
    )


@pytest.mark.parametrize(
    "key,value", [("Phone:", 41798), ("Phone：", 712), ("Office", dt.date(2025, 9, 15)), ("Mill", 72)]
)
@pytest.mark.parametrize("backwards", [False, True])
def test_a_second_field_or_a_date_cannot_confirm_a_detached_pair(tmp_path, key, value, backwards):
    path = tmp_path / "fields.xlsx"
    rows = {1: ["Station", "Tons"], 2: ["Mill", 17], 8: ["Dock", 24], 9: [key, value]}
    book(path, {r: (v[::-1] if backwards else v) for r, v in rows.items()})
    (result,) = doctwill.ingest(path)
    assert not any(
        e.get("header_rows") == [1] for p in result.chunks for e in p["evidence"] if e.get("table") == "A8:B9"
    )
    assert not any(
        c["cell"] in {"A9", "B9"} and c.get("field") == "Tons"
        for p in result.chunks
        for c in p.get("data", {}).get("cells", [])
    )


@pytest.mark.parametrize("label", ["Trial 1", "Week 2", "Zone 4", "3 Trials", "Rate 29"])
def test_a_number_in_a_column_heading_is_not_in_itself_a_date(tmp_path, label):
    path = tmp_path / "trial.xlsx"
    headings = ["Station", label, "Peak"]
    doc = book(path, {1: headings, 3: ["(a) Harbour"], 5: ["Mill", 17, 26]})
    assert doc.tables[-1].get("header_table") == 0
    assert doc.tables[-1]["headers"] == headings
    (result,) = doctwill.ingest(path)
    assert any(
        c["cell"] == "B5" and c.get("field") == label
        for p in result.chunks
        for c in p.get("data", {}).get("cells", [])
    )


@pytest.mark.parametrize("label", ["March 1", "31 March", "14 Feb.", "2025-08-14"])
def test_a_reporting_date_does_not_name_a_single_measurement(tmp_path, label):
    path = tmp_path / "trial.xlsx"
    doc = book(path, {1: ["Stock", "as at", label], 3: ["(a) Harbour"], 5: ["Mill", 17, 26]})
    assert "header_table" not in doc.tables[-1]
    (result,) = doctwill.ingest(path)
    assert not any(
        e.get("header_rows") == [1] for p in result.chunks for e in p["evidence"] if e.get("table") == "A5:C5"
    )
