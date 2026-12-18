"""A cell belongs to one merged area at most. Where a workbook puts it in two, the one that starts
first in reading order counts, and the other is ignored with a notice: no value is lost."""

import io
import zipfile

import doctwill
import pytest

xlwt = pytest.importorskip("xlwt")
openpyxl = pytest.importorskip("openpyxl")


def column(c):
    return "ABCDEFGHIJ"[c]


def xls(merges, values):
    book = xlwt.Workbook()
    sheet = book.add_sheet("Plan", cell_overwrite_ok=True)
    for top, bottom, left, right in merges:
        sheet.merge(top, bottom, left, right)
    for (r, c), value in values.items():
        sheet.write(r, c, value)
    data = io.BytesIO()
    book.save(data)
    return data.getvalue()


def xlsx(merges, values):
    book = openpyxl.Workbook()
    sheet = book.active
    sheet.title = "Plan"
    for (r, c), value in values.items():
        sheet.cell(r + 1, c + 1, value)
    data = io.BytesIO()
    book.save(data)
    refs = "".join(
        f'<mergeCell ref="{column(left)}{top + 1}:{column(right)}{bottom + 1}"/>'
        for top, bottom, left, right in merges
    )
    out = io.BytesIO()
    with zipfile.ZipFile(data) as source, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as copy:
        for item in source.infolist():
            part = source.read(item.filename)
            if item.filename == "xl/worksheets/sheet1.xml":
                merged = f'</sheetData><mergeCells count="{len(merges)}">{refs}</mergeCells>'
                part = part.replace(b"</sheetData>", merged.encode(), 1)
            copy.writestr(item, part)
    return out.getvalue()


MAKERS = {"xls": xls, "xlsx": xlsx}


def read(kind, merges, values):
    data = MAKERS[kind](merges, values)
    return doctwill.load_bytes(f"plan.{kind}", data, include_table_cells=True)


def notices(doc):
    return [w for w in doc.warnings if "merged area" in w]


@pytest.mark.parametrize("kind", MAKERS)
def test_a_repeated_merged_area_is_read_once(kind):
    values = {(0, 0): "Harbour plan", (2, 0): "Berth", (2, 1): "North quay"}
    doc = read(kind, [(0, 1, 0, 1), (0, 1, 0, 1)], values)
    assert all(text in doc.content for text in values.values())
    assert notices(doc) == [
        "Ignored a merged area of sheet Plan that overlaps one before it; its cells are read one by one."
    ]
    (table,) = doc.tables
    assert table["merges"] == [{"row": 1, "column": 1, "rowspan": 2, "colspan": 2}]


@pytest.mark.parametrize("kind", MAKERS)
def test_of_two_crossing_merged_areas_the_first_in_reading_order_counts(kind):
    # The wide area comes first in the file, the tall one first in reading order (B1 before A2).
    values = {(0, 1): "Quay", (1, 0): "Total", (1, 2): "42 berths", (3, 0): "Pier"}
    doc = read(kind, [(1, 1, 0, 2), (0, 2, 1, 1)], values)
    assert all(text in doc.content for text in values.values())
    assert len(notices(doc)) == 1
    (table,) = doc.tables
    assert table["merges"] == [{"row": 1, "column": 2, "rowspan": 3, "colspan": 1}]
    cells = {(c["row"], c["column"]): c["text"] for c in table["cells"]}
    assert cells[2, 1] == "Total" and cells[2, 3] == "42 berths"


@pytest.mark.parametrize("kind", MAKERS)
def test_merged_areas_that_only_touch_are_both_kept(kind):
    values = {(0, 0): "Inbound", (0, 2): "Outbound", (2, 0): "Monday", (2, 2): "Tuesday"}
    doc = read(kind, [(0, 1, 0, 1), (0, 1, 2, 3)], values)
    assert notices(doc) == []
    (table,) = doc.tables
    assert table["merges"] == [
        {"row": 1, "column": 1, "rowspan": 2, "colspan": 2},
        {"row": 1, "column": 3, "rowspan": 2, "colspan": 2},
    ]


@pytest.mark.parametrize("kind", MAKERS)
def test_many_repeated_merged_areas_cost_one_notice(kind):
    values = {(0, 0): "Harbour plan", (2, 0): "Berth"}
    doc = read(kind, [(0, 1, 0, 1)] * 3000, values)
    assert "Berth" in doc.content
    assert notices(doc) == [
        "Ignored 2999 merged areas of sheet Plan that overlap ones before them; their cells are read one by one."
    ]
