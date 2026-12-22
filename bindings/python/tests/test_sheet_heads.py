"""A table of a worksheet begins with the names of its columns in the Markdown of `load()`, below the lines that stand
above them. With merged cells it has tags, see test_heading_cells.py."""

import doctwill
import pytest
from doctwill.contextual import split_table_text

writer = pytest.importorskip("xlsxwriter")


def book(path, rows):
    """Rows from the first one down, as strings with `|` between their cells."""
    with writer.Workbook(path) as wb:
        sheet = wb.add_worksheet("Data")
        texts = {}
        for r, row in enumerate(rows):
            for c, text in enumerate(row.split("|")):
                if text:
                    texts[r, c] = float(text) if text.replace(".", "").isdigit() else text
        for (r, c), value in texts.items():
            sheet.write(r, c, value)
    return doctwill.load(path)


BODY = ["North|5.5|6", "South|7.5|8", "West|9.5|10"]


def lines(doc):
    """The text below the heading of the sheet."""
    text = doc.content
    return text[text.index("Data") :].split("\n")[1:]


def test_lines_above_the_names_stand_above_the_table(tmp_path):
    rows = ["Sales by region", "Figures in thousands", "Region|Net|Gross", *BODY]
    doc = book(tmp_path / "a.xlsx", rows)
    assert "\n".join(lines(doc)).strip().split("\n") == [
        "| Sales by region |",
        "| --- |",
        "| Figures in thousands |",
        "",
        "| Region | Net | Gross |",
        "| --- | --- | --- |",
        "| North | 5.5 | 6 |",
        "| South | 7.5 | 8 |",
        "| West | 9.5 | 10 |",
    ]
    (table,) = doc.tables
    # Each row keeps its place in the table and its text.
    kinds = [b["kind"] for b in doc.blocks[table["start_block"] : table["end_block"]]]
    assert kinds == ["table_row", "table_row", "table_header", "table_row", "table_row", "table_row"]
    assert (table["range"], table["rows"], table["header_rows"]) == ("A1:C6", 6, [3])
    assert table["headers"] == ["Region", "Net", "Gross"]
    blocks = doc.blocks[table["start_block"] : table["end_block"]]
    text = doc.content.encode()
    shown = [text[b["start"] : b["end"]].decode().split("\n")[0] for b in blocks]
    assert shown == [
        "| Sales by region |",
        "| Figures in thousands |",
        "| Region | Net | Gross |",
        "| North | 5.5 | 6 |",
        "| South | 7.5 | 8 |",
        "| West | 9.5 | 10 |",
    ]
    assert [b["source"]["row"] for b in blocks] == [1, 2, 3, 4, 5, 6]


def test_a_line_above_the_names_keeps_the_places_of_its_cells(tmp_path):
    rows = ["Unit:|t \\ day", "Region|Net|Gross|Tax", *(f"{row}|2" for row in BODY)]
    doc = book(tmp_path / "a.xlsx", rows)
    text = "\n".join(lines(doc)).strip()
    assert text.startswith(
        "| Unit: | t \\ day |\n| --- | --- |\n\n| Region | Net | Gross | Tax |\n| --- | --- | --- | --- |\n"
    )
    html = doctwill.convert(tmp_path / "a.xlsx", to="html")
    assert "<tr><td>Unit:</td><td>t \\ day</td><td></td><td></td></tr>" in html.replace("\n", "")


def test_of_several_rows_of_names_markdown_marks_the_first(tmp_path):
    rows = [
        "Sales by region",
        "Region|Net|Gross|Net|Gross",
        "|kg|t|kg|t",
        "North|5.5|6|7|8",
        "South|7.5|8|9|10",
    ]
    doc = book(tmp_path / "a.xlsx", rows)
    text = "\n".join(lines(doc)).strip()
    assert text.startswith(
        "| Sales by region |\n| --- |\n\n| Region | Net | Gross | Net | Gross |\n| --- | --- | --- | --- | --- |\n"
        "|  | kg | t | kg | t |\n| North |"
    )
    (table,) = doc.tables
    assert table["header_rows"] == [2, 3]
    kinds = [b["kind"] for b in doc.blocks[table["start_block"] : table["end_block"]]]
    assert kinds == ["table_row", "table_header", "table_row", "table_row", "table_row"]


@pytest.mark.parametrize("count", [60, 61, 62, 63, 64, 65, 200])
def test_the_length_of_a_table_changes_nothing(tmp_path, count):
    rows = ["Sales by region", "Region|Net|Gross", *(f"R{n}|{n}.5|{n}" for n in range(1, count + 1))]
    doc = book(tmp_path / "a.xlsx", rows)
    (table,) = doc.tables
    text = doc.content.encode()
    blocks = [
        text[b["start"] : b["end"]].decode() for b in doc.blocks[table["start_block"] : table["end_block"]]
    ]
    assert len(blocks) == count + 2
    assert blocks[0] == "| Sales by region |\n| --- |"
    assert blocks[1] == "| Region | Net | Gross |\n| --- | --- | --- |"
    assert blocks[2] == "| R1 | 1.5 | 1 |"
    assert blocks[-1] == f"| R{count} | {count}.5 | {count} |"


def test_names_without_rows_below_them_stay_as_they_are(tmp_path):
    doc = book(tmp_path / "a.xlsx", ["Sales by region", "Region|Net|Gross"])
    assert "\n".join(lines(doc)).strip() == (
        "| Sales by region |  |  |\n| --- | --- | --- |\n| Region | Net | Gross |"
    )


def test_a_limit_of_the_output_holds(tmp_path):
    rows = ["Sales by region", "Region|Net|Gross", *(f"R{n}|{n}.5|{n}" for n in range(1, 50))]
    path = tmp_path / "a.xlsx"
    whole = book(path, rows).content
    for limit in (len(whole), len(whole) - 1, len(whole) - 12, len(whole) - 40, 200, 90, 60):
        doc = doctwill.load(path, max_output_bytes=limit)
        assert len(doc.content.encode()) <= limit
        assert doc.content.count("Region |") <= 1


def split(text, size):
    return split_table_text(text, max_size=size, measure=len, split_text=lambda text: [text])


@pytest.mark.parametrize("above", [["Sales by region"], ["Sales by region", "In thousands"], ["Unit:|tons"]])
def test_passages_of_the_text_have_the_names_and_the_lines_above_them(tmp_path, above):
    rows = [*above, "Region|Net|Gross", *(f"R{n}|{n}.5|{n}" for n in range(1, 50))]
    parts = split(book(tmp_path / "a.xlsx", rows).content, 300)
    parts = [part for part in parts if "Data" not in part]
    assert len(parts) > 3
    for part in parts:
        assert len(part) <= 300
        assert "| Region | Net | Gross |\n| --- | --- | --- |\n| R" in part
        for text in "|".join(above).split("|"):
            assert part.count(text) == 1
    for n in range(1, 50):
        assert sum(f"| R{n} |" in part for part in parts) == 1


def test_long_lines_above_the_names_stand_in_one_passage(tmp_path):
    note = "All amounts are rounded, and those of the last quarter are estimates."
    rows = [note, "Region|Net|Gross", *(f"R{n}|{n}.5|{n}" for n in range(1, 50))]
    parts = split(book(tmp_path / "a.xlsx", rows).content, 200)
    assert sum(note in part for part in parts) == 1
    assert all("Region | Net" in part for part in parts if "| R3" in part)


def test_a_table_above_another_one_is_no_title(tmp_path):
    rows = ["Rate|Value", "Low|2.5", "High|3.5", "", "", "Region|Net|Gross", *BODY]
    parts = split(book(tmp_path / "a.xlsx", rows).content, 300)
    assert [part.count("Rate") for part in parts if "Region" in part] == [0]
    assert sum("| Low | 2.5 |" in part for part in parts) == 1


def test_a_chart_on_a_sheet_keeps_its_first_row_as_header(tmp_path):
    path = tmp_path / "a.xlsx"
    with writer.Workbook(path) as wb:
        sheet = wb.add_worksheet("Data")
        chart = wb.add_chart({"type": "line"})
        for column, name in enumerate(["2021", "Net", "Gross"]):
            values = [name if column else "Region", *(column * n + 0.5 for n in range(1, 5))]
            sheet.write_column(0, column, values if column else ["Region", "Year", "Total", "North", "South"])
        for column in (1, 2):
            chart.add_series(
                {
                    "name": ["Data", 0, column],
                    "categories": ["Data", 1, 0, 4, 0],
                    "values": ["Data", 1, column, 4, column],
                }
            )
        sheet.insert_chart("F2", chart)
    doc = doctwill.load(path)
    table = doc.tables[-1]
    blocks = doc.blocks[table["start_block"] : table["end_block"]]
    assert [b["kind"] for b in blocks] == ["table_header"] + ["table_row"] * 4


def test_a_workbook_in_xml_marks_the_names_too(tmp_path):
    rows = ["Sales by region", "Region|Net|Gross", *BODY]

    def cell(text):
        kind = "Number" if text.replace(".", "").isdigit() else "String"
        return f'<Cell><Data ss:Type="{kind}">{text}</Data></Cell>'

    body = "".join(f"<Row>{''.join(map(cell, row.split('|')))}</Row>" for row in rows)
    path = tmp_path / "a.xml"
    path.write_text(
        '<?xml version="1.0"?><?mso-application progid="Excel.Sheet"?>'
        '<Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" '
        'xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet">'
        f'<Worksheet ss:Name="Data"><Table>{body}</Table></Worksheet></Workbook>',
        encoding="utf-8",
    )
    text = doctwill.load(path).content
    assert "| Sales by region |\n| --- |\n\n| Region | Net | Gross |\n| --- | --- | --- |\n| North |" in text


@pytest.mark.parametrize(
    ("rows", "first"),
    [
        # A list of labels and values, and names above words: they look the same.
        (["Table", "Code|HRD48", "Name|Disability services", "Frequency|Annual"], "| Table |  |"),
        (["Flags", "Code|Description", "Q1|Blank too high", "Q2|Sensor failed"], "| Table |  |"),
        # Numbers below a name tell.
        (["Staff", "Region|Count", "North|210", "South|173"], "| Region | Count |"),
        (["Sites", "No|Place", "1|Town hall", "2|Library"], "| No | Place |"),
        # A date above numbers can be one of the values.
        (["Report", "Date|2026-03-31", "Companies|3", "Offices|12"], "| Report |  |"),
    ],
)
def test_two_columns_begin_with_names_only_above_numbers(tmp_path, rows, first):
    text = book(tmp_path / "a.xlsx", rows).content.replace("Flags", "Table")
    assert f"{first}\n| --- | --- |" in text
