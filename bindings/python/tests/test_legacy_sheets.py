"""Legacy Excel worksheets show what Excel shows, and form tables by the rules of XLSX worksheets."""

import io

import doctwill
import pytest

xlwt = pytest.importorskip("xlwt")


def ranges(doc):
    return [t["range"] for t in doc.tables]


def cells(doc, n=0):
    return {(c["row"], c["column"]): c["text"] for c in doc.tables[n]["cells"]}


def book(rows, *, formats=None, bold=(), hide_rows=(), hide_columns=(), merges=(), date1904=False, **options):
    """Rows are keyed by their one-based number. ``None`` leaves a cell empty. ``formats`` maps
    (row, zero-based column) to a number format."""
    wb = xlwt.Workbook()
    wb.dates_1904 = date1904
    s = wb.add_sheet("Data")
    for n, values in rows.items():
        for c, value in enumerate(values):
            if value is not None:
                code = (formats or {}).get((n, c), "General")
                style = xlwt.easyxf("font: bold on" if n in bold else "", num_format_str=code)
                s.write(n - 1, c, value, style)
    for n in hide_rows:
        s.row(n - 1).hidden = True
    for c in hide_columns:
        s.col(c).hidden = True
    for top, bottom, left, right, text in merges:
        s.write_merge(top - 1, bottom - 1, left, right, text)
    data = io.BytesIO()
    wb.save(data)
    return doctwill.load_bytes("book.xls", data.getvalue(), include_table_cells=True, **options)


# ---------------------------------------------------------------- display


@pytest.mark.parametrize(
    ("value", "code", "shown"),
    [
        (1.4300000000000002, "General", "1.43"),
        (1 / 3, "General", "0.333333333333333"),
        (0.4375, "h:mm", "10:30"),
        (1.005, "0.00", "1.01"),
        (8.4215, "0.000", "8.422"),
        (0.5, "# ?/?", "1/2"),
        (1e20, "0", "100000000000000000000"),
        (2.5, '"$"0.00000000000', "$2.50000000000"),
        (9.995, "0.00E+00", "1.00E+01"),
        (0, '_(* #,##0.0_);_(* (#,##0.0);_(* "-"?_);_(@_)', "-"),
        (-1234.5, '"$"#,##0.0_);("$"#,##0.0)', "($1,234.5)"),
        (-1234.5, '\\$#,##0.00_);"($"#,##0.00\\)', "($1,234.50)"),
        (-5, "[Red]0", "-5"),
        (45000, "M/D/YY", "2023-03-15"),
        (45000.5, "M/D/YY h:mm", "2023-03-15 12:00"),
        (2958465.5, "yyyy-mm-dd hh:mm", "9999-12-31 12:00"),
        (45000, "mm/dd/yyyy", "03/15/2023"),
        (-100, '#,##0.00 "Dr";#,##0.00 "Cr"', "100.00 Cr"),
        (-5, '0.0;"−"0.0', "−5.0"),
        (-5, "0.0;[Red]0.0", "-5.0"),
        (20260314, "0000\\/00\\/00", "2026/03/14"),
        (20260314, '0000"/"00"/"00', "2026/03/14"),
    ],
)
def test_displayed_number(value, code, shown):
    doc = book({1: ["Value", value]}, formats={(1, 1): code})
    assert cells(doc)[1, 2] == shown


def test_cells_tell_the_value_behind_their_text():
    rows = {1: ["Item", "Share", "Sum", "Start", "Count"], 2: ["a", 0.12345, 1234.5678, 45322, 7]}
    formats = {(2, 1): "0.0%", (2, 2): "#,##0.00", (2, 3): "D-MMM"}
    doc = book(rows, formats=formats)
    values = {c["column"]: c["value"] for c in doc.tables[0]["cells"] if "value" in c}
    assert values == {2: "0.12345", 3: "1234.5678", 4: "2024-01-31"}
    assert [cells(doc)[2, n] for n in (2, 3, 4, 5)] == ["12.3%", "1,234.57", "31-Jan", "7"]
    hidden = book({1: ["Item", 4711, 0.5]}, formats={(1, 1): ";;;", (1, 2): '"-"'})
    assert not any("value" in c for c in hidden.tables[0]["cells"])


def test_text_hidden_by_its_format():
    doc = book({1: ["Item", "secret", 4711]}, formats={(1, 1): ";;;", (1, 2): "0;-0;;@"})
    assert "secret" not in doc.content
    assert cells(doc)[1, 3] == "4711"


def test_dates_counted_from_1904():
    rows = {1: ["Start", 0], 2: ["Noon", 1.5], 3: ["Day", 43538]}
    formats = {(1, 1): "yyyy-mm-dd", (2, 1): "yyyy-mm-dd hh:mm", (3, 1): "M/D/YY"}
    shown = cells(book(rows, formats=formats, date1904=True))
    assert [shown[n, 2] for n in (1, 2, 3)] == ["1904-01-01", "1904-01-02 12:00", "2023-03-15"]


# ---------------------------------------------------------------- hidden rows and columns


def test_hidden_rows_and_columns_stay_out():
    rows = {n: [f"item-{n}", 8000 + n, 9000 + n, n * 2.5] for n in range(1, 7)}
    doc = book(rows, hide_rows=(3, 4), hide_columns=(1,))
    (table,) = doc.tables
    assert (table["range"], table["rows"], table["columns"]) == ("A1:D6", 4, 3)
    assert not any(f"item-{n}" in doc.content for n in (3, 4))
    assert "800" not in doc.content
    assert cells(doc)[3, 2] == "9005"
    sources = [b["source"]["row"] for b in doc.blocks if b["kind"] in ("table_header", "table_row")]
    assert sources == [1, 2, 5, 6]


def test_columns_that_only_have_a_width_show():
    wb = xlwt.Workbook()
    s = wb.add_sheet("Data")
    for n in range(3):
        s.write(n, 0, f"item-{n}")
        s.write(n, 1, f"note-{n}")
    s.col(1).width = 0x0900
    data = io.BytesIO()
    wb.save(data)
    doc = doctwill.load_bytes("book.xls", data.getvalue())
    assert "note-2" in doc.content


def test_rows_keep_their_numbers():
    doc = book({3: ["Item", "Sum"], 4: ["a", 3000], 5: ["b", 4000]})
    assert ranges(doc) == ["A3:B5"]
    sources = [b["source"]["row"] for b in doc.blocks if b["kind"] in ("table_header", "table_row")]
    assert sources == [3, 4, 5]


# ---------------------------------------------------------------- tables


def test_one_blank_row_between_tables():
    rows = {1: ["Item", "Sum"], 2: ["a", 3000], 4: ["Source", "Registry"]}
    assert ranges(book(rows)) == ["A1:B2", "A4:B4"]


def test_one_blank_row_inside_a_table():
    rows = {1: ["Field", "Type", "Meaning"], 2: ["id", "int", "key"], 4: ["name", "str", "label"]}
    assert ranges(book(rows, bold=(1,))) == ["A1:C4"]


def test_cells_with_spaces_only_are_empty():
    rows = {1: ["Item", "Sum", "  ", "Team", "Score"]} | {
        n: [f"i{n}", n * 3.5, " ", f"t{n}", n * 1.5] for n in (2, 3)
    }
    doc = book(rows | {4: [" ", "\xa0"], 5: ["Code", "Use"], 6: ["x", 7.5]})
    assert ranges(doc) == ["A1:B3", "D1:E3", "A5:B6"]


def test_tables_side_by_side():
    rows = {1: ["Item", "Sum", None, None, "Team", "Score"], 2: ["a", 3000, None, None, "b", 4000]}
    assert ranges(book(rows)) == ["A1:B2", "E1:F2"]


def test_merges_count_only_what_shows():
    rows = {n: [None, f"b{n}", f"c{n}", f"d{n}", f"e{n}"] for n in range(2, 7)} | {7: ["end"]}
    merges = [(1, 1, 0, 4, "Title"), (2, 6, 0, 0, "Group"), (7, 7, 2, 4, "from a hidden column on")]
    doc = book(rows, merges=merges, hide_rows=(4,), hide_columns=(2,))
    (table,) = doc.tables
    assert (table["range"], table["rows"], table["columns"]) == ("A1:E7", 6, 4)
    assert table["merges"] == [
        {"row": 1, "column": 1, "rowspan": 1, "colspan": 4},
        {"row": 2, "column": 1, "rowspan": 4, "colspan": 1},
        {"row": 6, "column": 3, "rowspan": 1, "colspan": 2},
    ]
    assert "c2" not in doc.content and "b4" not in doc.content
    assert cells(doc)[2, 3] == "d2" and cells(doc)[6, 3] == "from a hidden column on"


# ---------------------------------------------------------------- limits


def test_cells_past_the_limit():
    rows = {n: [f"item-{n}", n] for n in range(1, 40)}
    doc = book(rows, max_cells=20)
    assert ranges(doc) == ["A1:B10"] and "item-10 |" in doc.content and "item-11" not in doc.content
    assert doc.warnings == ["Left out the rows of sheet Data from row 11 on: max_cells (20) is reached."]
    doc = book(rows, max_output_bytes=40)
    assert ranges(doc) == ["A1:B1"] and "item-2" not in doc.content and len(doc.warnings) == 1
    with pytest.raises(doctwill.LimitError):
        book(rows, max_output_bytes=4)


def test_a_long_sheet_is_whole_and_says_so():
    rows = 20_000
    wb = xlwt.Workbook()
    s = wb.add_sheet("Data")
    for r in range(rows):
        for c, value in enumerate((r, r + 0.5, f"item {r}")):
            s.write(r, c, value)
    data = io.BytesIO()
    wb.save(data)
    d = doctwill.load_bytes("book.xls", data.getvalue())
    assert ranges(d) == [f"A1:C{rows}"]
    assert f"item {rows - 1}" in d.content
    assert "not shown" not in d.content
    assert not d.warnings and "incomplete" not in d.metadata


def test_what_a_workbook_hides_is_counted_without_names_or_values():
    wb = xlwt.Workbook()
    s = wb.add_sheet("Data")
    for r, values in enumerate([["Item", "Count", "Note"], ["a", 1, "x"], ["b", 2, "y"], ["c", 3, "z"]]):
        for c, value in enumerate(values):
            s.write(r, c, value)
    s.write(0, 3, 4711, xlwt.easyxf(num_format_str=";;;"))
    s.row(2).hidden = True
    s.row(5).hidden = True
    s.col(2).hidden = True
    for state in (1, 2):
        secret = wb.add_sheet(f"Secret {state}")
        secret.write(0, 0, "secret")
        secret.visibility = state
    data = io.BytesIO()
    wb.save(data)
    doc = doctwill.load_bytes("book.xls", data.getvalue())
    # Row 6 is empty: nothing is hidden in it.
    assert doc.metadata["hidden_content"] == {"sheets": 2, "rows": 1, "columns": 1, "cells": 1}
    assert "secret" not in doc.content and "4711" not in doc.content and "Note" not in doc.content
    assert not doc.warnings
    assert "hidden_content" not in book({1: ["a", "b"], 2: [1, 2]}).metadata
