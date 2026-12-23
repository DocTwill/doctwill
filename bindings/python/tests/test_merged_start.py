"""Merged cells whose first row or column is hidden. The file keeps their text in the hidden cell, and a spreadsheet program
shows it over what remains of the merged cell. So do `load()` and `ingest()`. A merged cell that is hidden as a whole stays
out and is counted, and so is a value that a file keeps below a merged cell."""

import io
import zipfile

import doctwill
import pytest

KINDS = ["xlsx", "xls", "ods", "xml"]


def xlsx(cells, merges, rows, columns, secret=()):
    file = io.BytesIO()
    with pytest.importorskip("xlsxwriter").Workbook(file) as book:
        sheet = book.add_worksheet("Report")
        hides = book.add_format({"num_format": ";;;"})
        for merge in merges:
            sheet.merge_range(*merge, "")
        for (row, column), value in cells.items():
            sheet.write(row, column, value, hides if (row, column) in secret else None)
        for row in rows:
            sheet.set_row(row, None, None, {"hidden": True})
        for column in columns:
            sheet.set_column(column, column, None, None, {"hidden": True})
    return file.getvalue()


def xls(cells, merges, rows, columns, secret=()):
    xlwt = pytest.importorskip("xlwt")
    book, hides = xlwt.Workbook(), xlwt.easyxf(num_format_str=";;;")
    sheet = book.add_sheet("Report", cell_overwrite_ok=True)
    for top, left, bottom, right in merges:
        sheet.merge(top, bottom, left, right)
    for (row, column), value in cells.items():
        sheet.write(row, column, value, *([hides] if (row, column) in secret else []))
    for row in rows:
        sheet.row(row).hidden = True
    for column in columns:
        sheet.col(column).hidden = True
    file = io.BytesIO()
    book.save(file)
    return file.getvalue()


def ods(cells, merges, rows, columns):
    def cell(row, column):
        value = cells.get((row, column))
        if value is None:
            value = ">"
        else:
            kind = "string" if isinstance(value, str) else f'float" office:value="{value}'
            value = f' office:value-type="{kind}"><text:p>{value}</text:p>'
        for top, left, bottom, right in merges:
            if (row, column) == (top, left):
                spans = f' table:number-rows-spanned="{bottom - top + 1}" table:number-columns-spanned="{right - left + 1}"'
                return f"<table:table-cell{spans}{value}</table:table-cell>"
            if top <= row <= bottom and left <= column <= right:
                return f"<table:covered-table-cell{value}</table:covered-table-cell>"
        return f"<table:table-cell{value}</table:table-cell>"

    def line(kind, at, hidden, content=""):
        shows = ' table:visibility="collapse"' if at in hidden else ""
        return f"<table:table-{kind}{shows}>{content}</table:table-{kind}>"

    last, right = max(row for row, _ in cells), max(column for _, column in cells)
    last, right = max([last, *(m[2] for m in merges)]), max([right, *(m[3] for m in merges)])
    names = {"office": "office", "text": "text", "table": "table"}
    names = " ".join(f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{v}:1.0"' for k, v in names.items())
    text = "".join(line("column", column, columns) for column in range(right + 1))
    for row in range(last + 1):
        text += line("row", row, rows, "".join(cell(row, column) for column in range(right + 1)))
    file = io.BytesIO()
    with zipfile.ZipFile(file, "w") as book:
        book.writestr("mimetype", "application/vnd.oasis.opendocument.spreadsheet")
        book.writestr(
            "content.xml",
            f'<office:document-content {names} office:version="1.3"><office:body><office:spreadsheet>'
            f'<table:table table:name="Report">{text}</table:table></office:spreadsheet></office:body></office:document-content>',
        )
    return file.getvalue()


def xml(cells, merges, rows, columns, secret=()):
    """Excel 2003 XML."""
    spans = {(top, left): (bottom - top, right - left) for top, left, bottom, right in merges}
    hidden = ' ss:Hidden="1"'
    text = "".join(f'<Column ss:Index="{column + 1}"{hidden}/>' for column in columns)
    for row in range(max(row for row, _ in [*cells, *spans]) + 1):
        text += f'<Row ss:Index="{row + 1}"{hidden * (row in rows)}>'
        for at in sorted({at for at in [*cells, *spans] if at[0] == row}):
            down, across = spans.get(at, (0, 0))
            style = f' ss:StyleID="{"hides" if at in secret else "Default"}"'
            text += f'<Cell ss:Index="{at[1] + 1}" ss:MergeDown="{down}" ss:MergeAcross="{across}"{style}>'
            if at in cells:
                value = cells[at]
                text += f'<Data ss:Type="{"String" if isinstance(value, str) else "Number"}">{value}</Data>'
            text += "</Cell>"
        text += "</Row>"
    names = "urn:schemas-microsoft-com:office:spreadsheet"
    style = '<Style ss:ID="Default"/><Style ss:ID="hides"><NumberFormat ss:Format=";;;"/></Style>'
    return (
        f'<?xml version="1.0"?><Workbook xmlns="{names}" xmlns:ss="{names}"><Styles>{style}</Styles>'
        f'<Worksheet ss:Name="Report"><Table>{text}</Table></Worksheet></Workbook>'
    ).encode()


def read(kind, folder, cells, merges, rows=(), columns=(), **options):
    """The document, its only table as rows of texts, and the text of its passages."""
    path = folder / f"report.{kind}"
    path.write_bytes(globals()[kind](cells, merges, rows, columns, **options))
    doc = doctwill.load(path, include_table_cells=True)
    (table,) = doc.tables
    grid = [[""] * table["columns"] for _ in range(table["rows"])]
    for cell in table["cells"]:
        for row in range(cell["row"], cell["row"] + cell["rowspan"]):
            for column in range(cell["column"], cell["column"] + cell["colspan"]):
                grid[row - 1][column - 1] = cell["text"]
    return doc, grid, "\n".join(str(chunk) for chunk in doctwill.ingest(path))


def table(names, *rows):
    lines = [names, *rows]
    return {(r, c): v for r, line in enumerate(lines) for c, v in enumerate(line) if v is not None}


RESULTS = table(
    ["Person", "Results", None, None, None, "System"],
    ["Name", "Place", "Points", "Time", "Date", "Level"],
    ["Ada", 1, 90.5, 12.25, 3, 7],
    ["Ben", 2, 80.5, 13.25, 4, 8],
    ["Cleo", 3, 70.5, 14.25, 5, 9],
)


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize("hidden", [(1,), (1, 2), (1, 3), (1, 2, 3)])
def test_a_heading_stands_over_the_columns_that_remain(kind, hidden, tmp_path):
    doc, grid, passages = read(kind, tmp_path, RESULTS, [(0, 1, 0, 4)], columns=hidden)
    left = 4 - len(hidden)
    assert grid[0] == ["Person", *["Results"] * left, "System"]
    assert grid[2][0] == "Ada" and len(grid) == 5
    assert "Results" in passages and "Place" not in passages + doc.content
    # The hidden columns hold values of their own, and those are counted as before.
    assert doc.metadata["hidden_content"] == {"columns": len(hidden)}


TOWNS = table(
    ["Region", "Town", "Q1", "Q2"],
    ["North", "Oslo", 11.5, 12.5],
    [None, "Bergen", 21.5, 22.5],
    [None, "Moss", 31.5, 32.5],
    ["South", "Rome", 41.5, 42.5],
    [None, "Bari", 51.5, 52.5],
)
REGIONS = [(1, 0, 3, 0), (4, 0, 5, 0)]


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize("hidden", [(1,), (1, 2)])
def test_a_label_stands_beside_the_rows_that_remain(kind, hidden, tmp_path):
    doc, grid, passages = read(kind, tmp_path, TOWNS, REGIONS, rows=hidden)
    left = 3 - len(hidden)
    assert [row[0] for row in grid] == ["Region", *["North"] * left, "South", "South"]
    assert "North" in passages and "Oslo" not in passages + doc.content
    assert doc.metadata["hidden_content"] == {"rows": len(hidden)}
    blocks = doctwill.read_layout(tmp_path / f"report.{kind}").to_dict()["blocks"]
    assert sum(block["text"].count("North") for block in blocks) == (left if kind == "xlsx" else 1)


@pytest.mark.parametrize("kind", ["xlsx", "xls", "xml"])
def test_a_label_that_its_format_hides_stays_out(kind, tmp_path):
    cells = TOWNS | {(1, 0): "LEAK"}
    doc, grid, passages = read(kind, tmp_path, cells, REGIONS, rows=(1,), secret={(1, 0)})
    assert [row[0] for row in grid] == ["Region", "", "", "South", "South"]
    layout = doctwill.read_layout(tmp_path / f"report.{kind}")
    assert "LEAK" not in passages + str(doc.to_dict()) + str(layout.to_dict())
    assert doc.metadata["hidden_content"] == {"rows": 1, "cells": 1}


@pytest.mark.parametrize("kind", KINDS)
def test_a_title_over_the_table_keeps_its_text(kind, tmp_path):
    cells = table(
        ["Results of the year"],
        [None, "Person", "Points", "Time"],
        [None, "Ada", 90.5, 12.25],
        [None, "Ben", 80.5, 13.25],
    )
    doc, grid, passages = read(kind, tmp_path, cells, [(0, 0, 0, 3)], columns=(0,))
    assert grid[:2] == [["Results of the year"] * 3, ["Person", "Points", "Time"]] and len(grid) == 4
    assert "Results of the year" in passages
    # The hidden column holds only a text that shows.
    assert "hidden_content" not in doc.metadata


@pytest.mark.parametrize("kind", KINDS)
def test_a_corner_begins_in_a_hidden_row_and_a_hidden_column(kind, tmp_path):
    cells = table(
        ["Person", None, "Results"],
        [None, None, "Points", "Time"],
        [None, "Ada", 90.5, 12.25],
        [None, "Ben", 80.5, 13.25],
    )
    merges = [(0, 0, 1, 1), (0, 2, 0, 3)]
    doc, grid, passages = read(kind, tmp_path, cells, merges, rows=(0,), columns=(0,))
    assert grid[0] == ["Person", "Points", "Time"] and len(grid) == 3
    assert "Person" in passages and "Results" not in passages + doc.content
    assert doc.metadata["hidden_content"] == {"rows": 1}


@pytest.mark.parametrize("kind", KINDS)
def test_an_empty_merged_cell_adds_no_column(kind, tmp_path):
    cells = table(["Person", "Points"], ["Ada", 90.5], ["Ben", 80.5], ["Cleo", 70.5])
    merges = [(0, 2, 0, 4), (1, 3, 3, 3)]
    _, grid, _ = read(kind, tmp_path, cells, merges, rows=(1,), columns=(2,))
    assert grid == [["Person", "Points"], ["Ben", "80.5"], ["Cleo", "70.5"]]


def test_each_of_several_equal_rows_shows_its_merged_cell(tmp_path):
    # OpenDocument stores equal rows once.
    cells = table([None, "Person", "Points", "Time"], ["Ada", None, None, 12.25], ["Ben", None, None, None])
    path = tmp_path / "report.ods"
    path.write_bytes(ods(cells, [(1, 0, 1, 2), (2, 0, 2, 2)], (), (0,)))
    with zipfile.ZipFile(path) as book:
        text = book.read("content.xml").decode()
    head, *rows = text.split("<table:table-row>")
    names, ada, ben = (f"<table:table-row>{row}" for row in rows)
    ada = ada.replace("table-row", 'table-row table:number-rows-repeated="4"', 1)
    # A value that a file keeps below each of them
    ada = ada.replace(
        "<table:covered-table-cell>", '<table:covered-table-cell office:value-type="string">', 1
    )
    ada = ada.replace("></table:covered", "><text:p>LEAK</text:p></table:covered", 1)
    with zipfile.ZipFile(path, "w") as book:
        book.writestr("mimetype", "application/vnd.oasis.opendocument.spreadsheet")
        book.writestr("content.xml", head + names + ada + ben)
    doc = doctwill.load(path)
    assert doc.content.count("Ada") == doc.content.count("12.25") == 4 and doc.content.count("Ben") == 1
    assert "LEAK" not in str(doc.to_dict()) + str(doctwill.ingest(path))
    assert doc.metadata["hidden_content"] == {"cells": 4}


@pytest.mark.parametrize("kind", KINDS)
def test_what_is_hidden_as_a_whole_stays_out(kind, tmp_path):
    cells = RESULTS | {(0, 1): "LEAK", (3, 0): "LEAK too"}
    merges = [(0, 1, 0, 2), (3, 0, 4, 0)]
    doc, grid, passages = read(kind, tmp_path, cells, merges, rows=(3, 4), columns=(1, 2))
    assert grid[0] == ["Person", "", "", "System"] and len(grid) == 3
    assert "LEAK" not in passages + str(doc.to_dict())
    assert doc.metadata["hidden_content"] == {"rows": 2, "columns": 2}


@pytest.mark.parametrize("kind", KINDS)
def test_a_value_below_a_merged_cell_stays_out(kind, tmp_path):
    below = {(0, 2): "LEAK", (3, 0): "LEAK too"}
    merges = [(0, 1, 0, 4), (2, 0, 4, 0)]
    doc, grid, passages = read(kind, tmp_path, RESULTS | below, merges, rows=(2,), columns=(1,))
    assert grid[0] == ["Person", "Results", "Results", "Results", "System"]
    assert [row[0] for row in grid[2:]] == ["Ada", "Ada"]
    assert "LEAK" not in passages + str(doc.to_dict())
    assert doc.metadata["hidden_content"] == {"rows": 1, "columns": 1, "cells": 3}
    if kind == "xml":
        # Its reader keeps no merged cells without a text.
        return
    # Nor does it show where the merged cell is empty.
    cells = {at: value for at, value in (RESULTS | below).items() if at not in ((0, 1), (2, 0))}
    doc, grid, passages = read(kind, tmp_path, cells, merges, rows=(2,), columns=(1,))
    assert grid[0] == ["Person", "", "", "", "System"] and [row[0] for row in grid[2:]] == ["", ""]
    assert "LEAK" not in passages + str(doc.to_dict())


def calculated(path, ref, merged=None, hidden=None, kind="array"):
    """A sheet whose cell B2 has a formula that fills `ref`, as the file says."""
    file = io.BytesIO()
    with pytest.importorskip("xlsxwriter").Workbook(file) as book:
        sheet = book.add_worksheet("Report")
        for row, line in enumerate(
            (["Region", None, "Check", "Note"], ["x", None, None, "ok"], ["North", None, "own", "ok"])
        ):
            sheet.write_row(row, 0, line)
        if merged:
            sheet.merge_range(merged, "")
        sheet.write_array_formula("B2:B2", '{=IF(A2="x","No","Yes")}', None, "No")
        if hidden == "column":
            sheet.set_column("B:B", None, None, {"hidden": True})
        elif hidden:
            sheet.set_row(1, None, None, {"hidden": True})
    with zipfile.ZipFile(file) as old, zipfile.ZipFile(path, "w") as new:
        for name in old.namelist():
            text = old.read(name)
            if name.endswith("sheet1.xml"):
                before = b'<f t="array" ref="B2">'
                assert text.count(before) == 1
                text = text.replace(before, f'<f t="{kind}" ref="{ref}">'.encode())
            new.writestr(name, text)
    (result,) = doctwill.ingest(path)
    return result, "\n".join(chunk["text"] for chunk in result.chunks)


@pytest.mark.parametrize(
    "ref, merged, hidden, place",
    [
        ("B2", "B2:C2", "column", "C2"),
        ("B2", "B2:B3", "row", "B3"),
        ("B2:B3", "B2:C2", "column", "C2"),
        ("B2:C2", "B2:C2", "column", "C2"),
        ("B2:D2", "B2:C2", "column", "C2:D2"),
        ("A1", "B2:C2", "column", "C2"),
        ("A1", None, None, "B2"),
        ("C3:A1", None, None, "B2"),
        ("D9:E12", None, None, "B2"),
        ("", None, None, "B2"),
    ],
)
def test_an_array_formula_keeps_its_result_where_it_shows(ref, merged, hidden, place, tmp_path):
    result, text = calculated(tmp_path / "report.xlsx", ref, merged, hidden)
    assert (result.status, result.warnings) == ("ok", [])
    formulas = [f for chunk in result.chunks for f in (chunk.get("program") or {}).get("formulas", ())]
    told = {(f.get("range") or f["cell"], f["expression"]) for f in formulas}
    assert told == {(place, '=IF(A2="x","No","Yes")')}
    assert "No" in text


@pytest.mark.parametrize("hidden, merged", [(None, None), ("column", "B2:C2"), ("row", "B2:B3")])
@pytest.mark.parametrize("ref", ["A1", "A1:A9", "B2", "B1:B2"])
def test_a_shared_formula_with_another_area_is_read(ref, hidden, merged, tmp_path):
    result, text = calculated(tmp_path / "report.xlsm", ref, merged, hidden, 'shared" si="0')
    assert (result.status, result.warnings) == ("ok", [])
    assert 'IF(A2="x"' in text
