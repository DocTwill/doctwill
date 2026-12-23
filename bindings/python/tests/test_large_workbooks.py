"""A table beyond a limit is read up to it. Every word says where it stands: SEEN shows, LEAK is hidden."""

import io
import re
import zipfile
from functools import partial
from unittest import mock

import doctwill
import pytest
import test_merged_start
import test_opendocument as od
from doctwill import ingestion

xlsxwriter = pytest.importorskip("xlsxwriter")


def passages(path, **limits):
    """The passages that ingest() makes under other limits, and its warnings."""
    with mock.patch.object(ingestion, "Loader", partial(doctwill.Loader, **limits)):
        (item,) = doctwill.ingest(path)
    if any("is reached" in warning for warning in item.warnings):
        assert item.status == "partial"
    return item.chunks, item.warnings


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
    for limit, value in (
        ("max_cells", 300),
        ("max_blocks", 150),
        ("max_output_bytes", len(whole.content) * 2 // 3),
    ):
        doc = doctwill.load(path, **{limit: value})
        rows = rows_of(doc.content)
        assert rows == list(range(1, len(rows) + 1)) and 100 < len(rows) < 150, limit
        assert doc.warnings == [
            f"Left out the rows of sheet Deliveries from row {len(rows) + 1} on: {limit} ({value}) is reached."
        ]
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
        assert warnings == [
            f"Left out the rows of sheet Deliveries from row {last + 1} on: {limit} ({value}) is reached."
        ]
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
    (left,) = (
        warning
        for warning in doc.warnings
        if "sheets, the first of them" in warning and "all rows" not in warning
    )
    count, first = re.fullmatch(
        r"Left out (\d+) sheets, the first of them Sheet (\d+): max_blocks \(60\) is reached\.", left
    ).groups()
    assert int(count) + int(first) == 40 == int(count) + len(doc.metadata["sheet_names"])
    packets, warnings = passages(path, max_cells=100)
    assert rows_of(str(packets), "s3") == [1, 2, 3, 4, 5] and any(
        "all rows of" in warning for warning in warnings
    )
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


@pytest.mark.parametrize("name", ["data.csv", "data.tsv"])
def test_a_text_table_ends_where_a_limit_is_reached(tmp_path, name):
    path, part = tmp_path / name, tmp_path / f"part-{name}"
    sign = "\t" if name.endswith("tsv") else ","
    rows = [("Part", "Load"), *((f"SEEN-a-{row}", row * 7) for row in range(2, 151))]
    # Below an empty line stands a table of its own. Its first rows wait until they show that.
    rows += [("Pump", "Flow", "Head"), *((f"SEEN-a-{row}", row, row * 3) for row in range(152, 201))]

    def text(count):
        lines = [sign.join(map(str, row)) + "\n" for row in rows[:count]]
        return "".join(lines[:150]) + ("\n" + "".join(lines[150:]) if count > 150 else "")

    path.write_text(text(200), encoding="utf-8")
    whole = doctwill.load(path)
    assert len(whole.tables) == 2 and not whole.warnings
    exact = {"max_blocks": 200, "max_cells": 450, "max_output_bytes": len(whole.content)}
    assert whole.metadata["row_count"] == 200 and doctwill.load(path, **exact).to_dict() == whole.to_dict()
    for limit, value in [
        *(("max_blocks", n) for n in (1, 90, *range(148, 160), 199)),
        *(("max_cells", n) for n in (2, 181, *range(296, 330, 3), 449)),
        *(("max_output_bytes", n) for n in range(60, len(whole.content), 97)),
    ]:
        doc = doctwill.load(path, include_table_cells=True, **{limit: value})
        count = doc.metadata["row_count"]
        assert doc.warnings == [f"Left out the rows from row {count + 1} on: {limit} ({value}) is reached."]
        assert (
            doc.metadata["incomplete"]
            and {"max_blocks": count, "max_output_bytes": len(doc.content)}.get(limit, 0) <= value
        )
        # It is what the file would give if it ended there, but for the width of the first line.
        part.write_text(text(count), encoding="utf-8")
        short = doctwill.load(part, include_table_cells=True)
        if limit != "max_output_bytes":
            assert (doc.content, doc.tables, doc.blocks) == (short.content, short.tables, short.blocks), (
                limit,
                value,
            )
        assert [t["rows"] for t in doc.tables] == [t["rows"] for t in short.tables] or 150 < count < 156
        assert rows_of(doc.content) == [row for row in range(2, count + 1) if row != 151]
    with pytest.raises(doctwill.LimitError, match="max_cells"):
        doctwill.load(path, max_cells=1)
    packets, warnings = passages(path, max_blocks=40)
    assert rows_of(str(packets)) == list(range(2, 41)) and all(
        "partial document" in p["limitations"] for p in packets
    )
    assert warnings == ["Left out the rows from row 41 on: max_blocks (40) is reached."]


@pytest.mark.parametrize("kind", ["xlsx", "xls", "ods"])
def test_a_merged_cell_that_begins_to_show_beyond_the_end_is_left_out(kind, tmp_path):
    # Beside rows 11 to 20 stands a merged cell, and it shows from row 16 on.
    cells = {(row, column): f"SEEN-a-{row + 1}-{column}" for row in range(30) for column in range(2)}
    cells |= {(row, 0): "LEAK" for row in range(10, 15)} | {(10, 3): "SEEN-b-1"}
    path = tmp_path / f"plan.{kind}"
    path.write_bytes(getattr(test_merged_start, kind)(cells, [(10, 3, 19, 3)], range(10, 15), ()))
    whole = doctwill.load(path)
    shown = [*range(1, 11), *range(16, 31)]
    assert rows_of(whole.content) == shown and rows_of(whole.content, "b") == [1]
    assert not whole.warnings and whole.metadata["hidden_content"] == {"rows": 5}
    ends = set()
    for limit, values in {
        "max_cells": range(3, 51),
        "max_blocks": range(3, len(whole.blocks)),
        "max_output_bytes": range(150, len(whole.content.encode()), 7),
    }.items():
        for value in values:
            doc = doctwill.load(path, **{limit: value})
            packets, notes = passages(path, **{limit: value})
            for told, warnings in ((doc.content, doc.warnings), (str(packets), notes)):
                rows = rows_of(told)
                assert rows == shown[: len(rows)] and "LEAK" not in told, (limit, value)
                assert rows_of(told, "b") == [1] * (16 in rows), (limit, value)
                # In the passages, rows are no blocks.
                assert (warnings == []) == (rows == shown), (limit, value)
                if rows != shown:
                    first = shown[len(rows)]
                    reached = f"{limit} ({value}) is reached."
                    assert warnings == [f"Left out the rows of sheet Report from row {first} on: {reached}"]
                    ends.add(first)
            assert set(doc.metadata.get("hidden_content", {})) <= {"rows"}, (limit, value)
    assert {11, 16, 17} & ends == {16, 17}


def test_an_old_workbook_ends_where_a_limit_is_reached(tmp_path):
    xlwt = pytest.importorskip("xlwt")
    path, book = tmp_path / "old.xls", xlwt.Workbook()
    for name, rows in (("a", 200), ("b", 12)):
        sheet = book.add_sheet(name)
        for row in range(rows):
            sheet.write(row, 0, f"LEAK-{row}" if row in (4, 170) else f"SEEN-{name}-{row + 1}")
            sheet.write(row, 1, row * 7)
        for row in (4, 170):
            sheet.row(row).hidden = True
    book.save(str(path))
    whole = doctwill.load(path)
    shown = [row for row in range(1, 201) if row not in (5, 171)]
    assert rows_of(whole.content) == shown and not [
        w for w in whole.warnings if "limit" in w or "reached" in w
    ]
    for limit, value in (
        ("max_cells", 300),
        ("max_blocks", 120),
        ("max_output_bytes", len(whole.content) // 2),
    ):
        doc = doctwill.load(path, **{limit: value})
        rows = rows_of(doc.content)
        assert 90 < len(rows) < 150 and rows == shown[: len(rows)] and doc.metadata["incomplete"], limit
        assert rows_of(doc.content, "b") == [1, 2, 3, 4, *range(6, 13)] and "LEAK" not in str(doc.to_dict())
        (cut,) = (warning for warning in doc.warnings if "is reached" in warning)
        assert (
            cut == f"Left out the rows of sheet a from row {rows[-1] + 1} on: {limit} ({value}) is reached."
        )
        packets, warnings = passages(path, **{limit: value})
        assert rows_of(str(packets)) == rows and cut in warnings and "LEAK" not in str(packets)
    with pytest.raises(doctwill.LimitError):
        doctwill.load(path, max_blocks=0)


def unpacked(path):
    with zipfile.ZipFile(path) as package:
        return sum(part.file_size for part in package.infolist())


def rewritten(path, part, change):
    """The workbook with one part changed."""
    with zipfile.ZipFile(path) as package:
        parts = {name: package.read(name) for name in package.namelist()}
    parts[part] = change(parts[part].decode()).encode()
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as package:
        for name, data in parts.items():
            package.writestr(name, data)


def test_cells_that_show_nothing_do_not_count_as_unpacked_bytes(tmp_path):
    path = tmp_path / "styled.xlsx"
    with xlsxwriter.Workbook(path) as book:
        grey = book.add_format({"bg_color": "#eeeeee"})
        sheet = book.add_worksheet("Plan")
        filled(sheet, "a", 20)
        for row in range(20, 3000):
            for column in range(8):
                sheet.write_blank(row, column, None, grey)
        filled(book.add_worksheet("Notes"), "b", 3)
    whole = doctwill.load(path)
    size = unpacked(path)
    # The rows themselves stay, the empty cells go.
    doc = doctwill.load(path, max_archive_bytes=size // 2)
    assert doc.to_dict() == whole.to_dict() and not doc.warnings
    packets, warnings = passages(path, max_archive_bytes=size // 2)
    assert not warnings and rows_of(str(packets)) == list(range(1, 21))


def test_a_package_beyond_the_limit_ends_at_a_row(tmp_path):
    path = tmp_path / "long.xlsx"
    with xlsxwriter.Workbook(path, {"strings_to_numbers": False}) as book:
        shut = book.add_format({"hidden": True})
        small = book.add_worksheet("First")
        filled(small, "a", 3)
        sheet = book.add_worksheet("Long")
        for row in range(900):
            sheet.write_formula(row, 0, f"=1+{row}", shut, row)
            sheet.write_number(row, 1, row)
        sheet.set_column(3, 3, None, None, {"hidden": True})
        sheet.write_string(0, 3, "LEAK column")
        # What stands below a merged cell, and the formulas of a protected sheet, are told after the cells.
        sheet.merge_range(2, 5, 4, 6, "SEEN-m-1")
        sheet.write_string(3, 6, "LEAK merged")
        sheet.protect()
        filled(book.add_worksheet("Last"), "c", 3)
    size = unpacked(path)
    with zipfile.ZipFile(path) as package:
        long = package.getinfo("xl/worksheets/sheet2.xml").file_size
    limit = size - long // 2
    doc = doctwill.load(path, max_archive_bytes=limit)
    (merged,) = doctwill.load(path).warnings
    (warning,) = [warning for warning in doc.warnings if warning != merged]
    row = int(
        re.fullmatch(
            rf"Left out the rows of sheet Long from row (\d+) on: max_archive_bytes \({limit}\) is reached.",
            warning,
        )[1]
    )
    assert 300 < row < 460 and doc.metadata["incomplete"]
    numbers = [
        int(line.split("|")[2]) for line in doc.content.splitlines() if re.match(r"\| \d+ \| \d+ \|", line)
    ]
    assert numbers == list(range(row - 1))
    assert rows_of(doc.content) == rows_of(doc.content, "c") == [1, 2, 3] and "SEEN-m-1" in doc.content
    packets, warnings = passages(path, max_archive_bytes=limit)
    assert warnings == [warning]
    for text in (str(doc.to_dict()), str(packets)):
        assert "LEAK" not in text and "1+" not in text
    # No room for the sheets at all
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load(path, max_archive_bytes=4000)


def test_a_package_beyond_the_limit_keeps_the_text_of_a_merged_cell_that_begins_hidden(tmp_path):
    path = tmp_path / "hidden.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Plan")
        for row in range(2000):
            hidden = 9 < row < 1990
            for column in range(8):
                sheet.write_string(row, column, "LEAK" if hidden else f"SEEN-a-{row + 1}-{column}")
            if hidden:
                sheet.set_row(row, None, None, {"hidden": True})
        # The first one shows from row 1991 on, the second one nowhere.
        sheet.merge_range(1500, 9, 1992, 9, "SEEN-b-1")
        sheet.merge_range(1500, 10, 1600, 10, "LEAK too")
    whole = doctwill.load(path)
    limit = unpacked(path) // 2
    doc = doctwill.load(path, max_archive_bytes=limit)
    assert doc.to_dict() == whole.to_dict() and not doc.warnings
    packets, warnings = passages(path, max_archive_bytes=limit)
    assert not warnings
    for told in (doc.content, str(packets)):
        assert rows_of(told, "b") == [1] and "LEAK" not in told
        assert rows_of(told) == [*range(1, 11), *range(1991, 2001)]


def test_a_sheet_whose_end_is_too_far_away_is_left_out(tmp_path):
    path = tmp_path / "far.xlsx"
    with xlsxwriter.Workbook(path) as book:
        filled(book.add_worksheet("First"), "a", 3)
        long = book.add_worksheet("Long")
        for row in range(3000):
            long.write_row(row, 0, [777, 777, 777])
        filled(book.add_worksheet("Last"), "c", 3)
    # What follows the cells tells which of them lie below others. This is not found here.
    left_out = "Left out all rows of sheet Long: max_archive_bytes (40000) is reached."
    doc = doctwill.load(path, max_archive_bytes=40_000)
    assert doc.warnings == [left_out] and doc.metadata["incomplete"]
    assert rows_of(doc.content) == rows_of(doc.content, "c") == [1, 2, 3]
    packets, warnings = passages(path, max_archive_bytes=40_000)
    assert warnings == [left_out]
    # The hash of the file can hold these digits as well.
    found = str(doc.to_dict()) + str(packets)
    assert "777" not in found.replace(doc.metadata["sha256"], "")


@pytest.mark.parametrize("shows", [True, False])
def test_charts_do_not_tell_rows_that_were_not_read(tmp_path, shows):
    path = tmp_path / "chart.xlsx"
    with xlsxwriter.Workbook(path) as book:
        view = book.add_worksheet("View")
        filled(view, "a", 2)
        data = book.add_worksheet("Data")
        if not shows:
            data.hide()
        for row in range(900):
            data.write_string(row, 0, f"{'LEAK' if row > 700 else 'SEEN'}-d-{row + 1}")
            data.write_number(row, 1, row)
        for row in range(701, 900):
            data.set_row(row, None, None, {"hidden": True})
        chart = book.add_chart({"type": "column"})
        chart.add_series(
            {
                "categories": "=Data!$A$1:$A$900",
                "values": "=Data!$B$1:$B$900",
                "categories_data": [f"{'LEAK' if row > 700 else 'SEEN'}-d-{row + 1}" for row in range(900)],
                "values_data": list(range(900)),
            }
        )
        view.insert_chart("D2", chart)
    whole = doctwill.load(path)
    assert "LEAK" not in str(whole.to_dict()) and "SEEN-d-600" in whole.content
    with zipfile.ZipFile(path) as package:
        long = package.getinfo("xl/worksheets/sheet2.xml").file_size
    # Of a sheet that does not show, only its hidden rows are of interest here.
    limit = unpacked(path) - (long // 2 if shows else long - 1000)
    doc = doctwill.load(path, max_archive_bytes=limit)
    (warning,) = doc.warnings
    place = "rows of sheet Data" if shows else "points of charts on xl/worksheets/sheet2.xml"
    assert f"Left out the {place} from row " in warning and f"max_archive_bytes ({limit})" in warning
    assert "LEAK" not in str(doc.to_dict()) and "SEEN-d-3" in doc.content


def ods(path, *parts, styles=""):
    path.write_bytes(od.package("ods", "".join(parts), styles))
    return path


def ods_row(name, number, *cells, **attributes):
    return od.row(*[od.cell(f"SEEN-{name}-{number}-{column}") for column in range(2)], *cells, **attributes)


def ods_sheet(name, rows, **attributes):
    return od.table(*[ods_row(name, row + 1) for row in range(rows)], name=name, **attributes)


def test_an_opendocument_sheet_beyond_the_limit_ends_at_a_row(tmp_path):
    grey = od.cell(style_name="grey", number_columns_repeated=40)
    leak, hidden = od.cell("LEAK"), {4, 5, *range(300, 340)}
    rows = []
    for row in range(900):
        shut = {"visibility": "collapse"} if row in hidden else {}
        name = "x-LEAK" if row in hidden else "b"
        area = [od.cell("", number_columns_repeated=3)]
        if row == 200:
            area = [od.cell("SEEN-m-1", number_columns_spanned=2, number_rows_spanned=3), od.COVERED, leak]
        elif row in (201, 202):
            area = [od.tag("covered-table-cell", od.p("LEAK"), number_columns_repeated=2), leak]
        number = f'<table:table-cell office:value-type="float" office:value="{row}"/>'
        rows.append(ods_row(name, row + 1, *area, number, grey, **shut))
    long = od.table(
        od.tag("table-column", number_columns_repeated=4),
        od.tag("table-column", visibility="collapse"),
        od.tag("table-row-group", "".join(rows)),
        name="b",
    )
    styles = '<style:style style:name="ta2" style:family="table"><style:table-properties table:display="false"/></style:style>'
    # Nobody sees the rows of these sheets, so they take no room.
    gone = [
        od.table(*[od.row("LEAK" * 9)] * 300, name="x", **shut)
        for shut in ({"style_name": "ta2"}, {"display": "false"})
    ]
    path = ods(tmp_path / "plan.ods", ods_sheet("a", 3), *gone, long, ods_sheet("c", 3), styles=styles)
    whole = doctwill.load(path)
    shown = [row + 1 for row in range(900) if row not in hidden]
    assert rows_of(whole.content, "b") == shown and rows_of(whole.content, "c") == [1, 2, 3]
    size, seen = unpacked(path), set()
    for limit in range(size // 4 + 1, size, size // 50):
        doc = doctwill.load(path, max_archive_bytes=limit)
        packets, notes = passages(path, max_archive_bytes=limit)
        for told, warnings in ((doc.content, doc.warnings), (str(packets), notes)):
            assert "LEAK" not in told and rows_of(told) == rows_of(told, "c") == [1, 2, 3], limit
            rows = rows_of(told, "b")
            assert rows == shown[: len(rows)] and rows_of(told, "m") == [1] * (201 in rows), limit
            cut = [warning for warning in warnings if "is reached" in warning]
            reached = f"max_archive_bytes ({limit}) is reached."
            if rows == shown:
                assert not cut, limit
            else:
                first = shown[len(rows)]
                assert cut == [f"Left out the rows of sheet b from row {first} on: {reached}"]
                seen.add(first)
        assert "LEAK" not in str(doc.to_dict())
        assert doc.metadata.get("incomplete", False) == (rows != shown)
    assert len(seen) > 15 and max(seen) > 700
    # The empty cells and the hidden sheets go first.
    assert doctwill.load(path, max_archive_bytes=size * 2 // 3).to_dict() == whole.to_dict()
    # A body is looked through up to four times the limit.
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load(path, max_archive_bytes=size // 5)


def test_an_opendocument_body_beyond_the_size_of_a_part_ends_at_a_row(tmp_path):
    path = tmp_path / "even.ods"
    row = od.row(*[od.cell("same")] * 9)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as package:
        body = od.package("ods", od.table(row * 9_000) + ods_sheet("c", 3))
        with zipfile.ZipFile(io.BytesIO(body)) as stored:
            package.writestr("content.xml", stored.read("content.xml"))
    # A part of 5 MB is stored in a few kilobytes.
    doc = doctwill.load(path)
    (warning,) = doc.warnings
    left_out = r"Left out the rows of sheet Data from row (\d+) on: xml_part_bytes \(4194304\) is reached."
    kept = int(re.fullmatch(left_out, warning)[1]) - 1
    assert 7_000 < kept < 9_000 and doc.content.count("same") == 9 * kept
    assert rows_of(doc.content, "c") == [1, 2, 3]
    packets, warnings = passages(path)
    assert warnings == [warning] and rows_of(str(packets), "c") == [1, 2, 3]
