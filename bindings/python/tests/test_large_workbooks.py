"""A workbook beyond a limit is read up to it. Every word says where it stands: SEEN shows, LEAK is hidden."""

import re

import doctwill
import pytest
from doctwill import Loader, _convert

xlsxwriter = pytest.importorskip("xlsxwriter")


def passages(path, **limits):
    """The passages that ingest() makes under other limits, and its warnings."""
    ((_, told, error),) = _convert._parsed(path, Loader(**limits), 1, None, 4096, False)
    if error:
        raise error
    return [packet for packet, _ in told[4][0]], told[2].warnings


def rows_of(text, sheet="a"):
    return sorted({int(row) for row in re.findall(rf"SEEN-{sheet}-(\d+)", text)})


def filled(sheet, name, rows, columns=2):
    for row in range(rows):
        for column in range(columns):
            sheet.write_string(row, column, f"SEEN-{name}-{row + 1}-{column}")


def test_only_cells_count_and_not_the_places_between_them(tmp_path):
    path = tmp_path / "wide.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Wide")
        for row in range(30):
            sheet.write_string(row, 0, f"SEEN-a-{row + 1}")
            sheet.write_number(row, 1 + row * 7, row)
    # 60 cells on a grid of 30 rows and 205 columns
    doc = doctwill.load(path, max_cells=60)
    assert rows_of(doc.content) == list(range(1, 31)) and not doc.warnings
    packets, warnings = passages(path, max_cells=60)
    assert rows_of(str(packets)) == list(range(1, 31)) and not warnings


def test_formulas_without_a_result_do_not_count_as_blocks_of_the_passages(tmp_path):
    path = tmp_path / "formulas.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Costs")
        filled(sheet, "a", 3)
        for row in range(3, 60):
            sheet.write_formula(row, 1, '=IF(A1="","","")', None, "")
    packets, _ = passages(path, max_blocks=20)
    assert rows_of(str(packets)) == [1, 2, 3]
    assert rows_of(doctwill.load(path, max_blocks=20).content) == [1, 2, 3]


def test_hidden_rows_do_not_count(tmp_path):
    path = tmp_path / "hidden.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Costs")
        sheet.merge_range("A1:B1", "SEEN-a-1")
        sheet.write_string("A2", "SEEN-a-2")
        for row in range(2, 90):
            sheet.write_string(row, 0, f"LEAK-{row}")
            sheet.set_row(row, None, None, {"hidden": True})
    for told in (doctwill.load(path, max_blocks=5).content, str(passages(path, max_blocks=5)[0])):
        assert rows_of(told) == [1, 2] and "LEAK" not in told


def test_a_sheet_ends_where_a_limit_is_reached_and_the_others_follow(tmp_path):
    path = tmp_path / "large.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet, notes = book.add_worksheet("Deliveries"), book.add_worksheet("Notes")
        filled(sheet, "a", 200)
        sheet.set_row(150, None, None, {"hidden": True})
        sheet.write_string(150, 0, "LEAK")
        sheet.insert_textbox("E2", "SEEN in a box")
        chart = book.add_chart({"type": "column"})
        chart.set_title({"name": "SEEN above a chart"})
        chart.add_series({"values": "=Notes!$B$1:$B$2", "name": "Loads"})
        sheet.insert_chart("E9", chart)
        filled(notes, "b", 2)
    whole = doctwill.load(path)
    for limit, value in (("max_cells", 300), ("max_blocks", 150), ("max_output_bytes", len(whole.content) * 2 // 3)):
        doc = doctwill.load(path, **{limit: value})
        rows = rows_of(doc.content)
        assert rows == list(range(1, len(rows) + 1)) and 100 < len(rows) < 150, limit
        assert doc.warnings == [f"Left out the rows of sheet Deliveries from row {len(rows) + 1} on: {limit} ({value}) is reached."]
        assert doc.metadata["incomplete"] and doc.metadata["sheet_names"] == ["Deliveries", "Notes"]
        assert len(doc.content) <= value or limit != "max_output_bytes"
        for text in ("SEEN in a box", "SEEN above a chart", "SEEN-b-1-0", "SEEN-b-2-1"):
            assert text in doc.content, (limit, text)
        assert doc.metadata["total_cells"] == 2 * len(rows) + 4
        packets, warnings = passages(path, **{limit: value})
        told = str(packets)
        assert "LEAK" not in doc.content + told and rows_of(told, "b") == [1, 2]
        if limit == "max_blocks":
            assert rows_of(told) == [r for r in range(1, 201) if r != 151] and not warnings
            continue
        last = rows_of(told)[-1]
        assert rows_of(told) == [r for r in range(1, last + 1) if r != 151] and last < 200
        assert warnings == [f"Left out the rows of sheet Deliveries from row {last + 1} on: {limit} ({value}) is reached."]
        assert all("partial document" in packet["limitations"] for packet in packets)
        (overview,) = (packet["text"] for packet in packets if packet["kind"] == "workbook")
        assert f"read only up to row {last}" in overview


def test_what_just_fits_is_whole(tmp_path):
    path = tmp_path / "exact.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Data")
        # Two tables side by side, of which each writes a block for a row
        filled(sheet, "a", 40)
        for row in range(5, 30):
            sheet.write_string(row, 4, f"SEEN-b-{row + 1}")
            sheet.write_string(row, 5, f"SEEN-c-{row + 1}")
        filled(book.add_worksheet("Next"), "d", 2)
    whole = doctwill.load(path)
    limits = {
        "max_cells": whole.metadata["total_cells"],
        "max_blocks": len(whole.blocks),
        "max_output_bytes": len(whole.content.encode()),
    }
    assert doctwill.load(path, **limits).to_dict() == whole.to_dict()
    for limit, value in limits.items():
        doc = doctwill.load(path, **{limit: value - 1})
        assert "is reached" in doc.warnings[0], limit
        assert rows_of(doc.content)[-1] < 40 or rows_of(doc.content, "d") != [1, 2], limit


def test_sheets_without_room_are_named_once(tmp_path):
    path = tmp_path / "many.xlsx"
    with xlsxwriter.Workbook(path) as book:
        for i in range(40):
            filled(book.add_worksheet(f"Sheet {i}"), f"s{i}", 5)
    doc = doctwill.load(path, max_blocks=60)
    assert len(doc.blocks) == 60 and len(doc.warnings) < 8
    (left,) = (warning for warning in doc.warnings if "sheets, the first of them" in warning and "all rows" not in warning)
    count, first = re.fullmatch(r"Left out (\d+) sheets, the first of them Sheet (\d+): max_blocks \(60\) is reached\.", left).groups()
    assert int(count) + int(first) == 40 == int(count) + len(doc.metadata["sheet_names"])
    packets, warnings = passages(path, max_cells=100)
    assert rows_of(str(packets), "s3") == [1, 2, 3, 4, 5] and any("all rows of" in warning for warning in warnings)
    with pytest.raises(doctwill.LimitError):
        doctwill.load(path, max_blocks=0)


def test_values_behind_an_area_without_room_stay_hidden(tmp_path):
    path = tmp_path / "areas.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Areas")
        sheet.merge_range("A1:D40", "SEEN-a-1")
        for row in range(1, 40):
            sheet.write_string(row, 2, f"LEAK-{row}")
        sheet.write_string("F1", "SEEN-b-1")
    doc = doctwill.load(path, max_cells=80, include_table_cells=True)
    assert "The tables show a merged area as single cells: max_cells (80) is reached." in doc.warnings
    packets, _ = passages(path, max_cells=80)
    for told in (str(doc.to_dict()), str(packets)):
        assert "LEAK" not in told and "SEEN-a-1" in told and "SEEN-b-1" in told
