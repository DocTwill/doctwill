"""Regression cases for typed loaders. No external service is used."""

import csv
import datetime as dt
import io
import random

import doctwill
import pytest
from doctwill._native import DelimitedReader


def small_xls(formula=False):
    xlwt = pytest.importorskip("xlwt")
    book = xlwt.Workbook()
    sheet = book.add_sheet("台灣")
    sheet.write_merge(0, 0, 0, 2, "Plan")
    for i, label in enumerate(("ID", "Date", "Price")):
        sheet.write(1, i, label)
    sheet.write(2, 0, "007")
    sheet.write(2, 1, dt.date(2020, 1, 2), xlwt.easyxf(num_format_str="yyyy-mm-dd"))
    sheet.write(2, 2, 99.75)
    sheet.write(3, 0, "002")
    sheet.row(3).hidden = True
    sheet.col(2).hidden = True
    if formula:
        sheet.write(3, 2, xlwt.Formula("C3+1"))
    stream = io.BytesIO()
    book.save(stream)
    return stream.getvalue()


def test_direct_biff_replay_and_visibility(monkeypatch):
    from doctwill.workbook import reader

    monkeypatch.setattr(reader, "_from_xls", lambda *_: pytest.fail("unexpected external conversion"))
    source = io.BytesIO(small_xls())
    with doctwill.read_workbook(source, filename="mislabeled.xlsx") as book:
        (sheet,) = book.sheets
        assert sheet.name == "台灣"
        assert sheet.merges == ("A1:C1",)
        assert sheet.hidden_rows == (4,) and sheet.hidden_columns == ("C",)
        (table,) = sheet.tables
        rows = list(table.iter_rows())
        assert rows[0].values == ("007", dt.date(2020, 1, 2), 99.75)
        assert rows[1].hidden
        assert list(table.iter_rows()) == rows
    assert not source.closed
    with pytest.raises(doctwill.WorkbookError):
        list(table.iter_rows())


def test_only_a_named_engine_converts(monkeypatch):
    from doctwill.workbook import reader

    called = []

    def convert(*args):
        called.append(1)
        raise RuntimeError("compatibility")

    monkeypatch.setattr(reader, "_from_xls", convert)
    blob = small_xls(formula=True)
    for options in ({}, {"xls_engine": "auto"}, {"xls_engine": "native"}):
        with doctwill.read_workbook(blob, include_formulas=True, **options) as book:
            (sheet,) = book.sheets
            assert sheet.formulas == {"C4": "=C3+1"} and sheet.merges == ("A1:C1",)
            first, second = sheet.tables[0].iter_rows()
            assert first.values == ("007", dt.date(2020, 1, 2), 99.75)
            # The writer of this file leaves out what the formula gives.
            assert second.values == ("002", None, None) and second.hidden
            assert second.uncached_formulas == {"Price": "=C3+1"}
    assert not called
    for data in (blob, small_xls()):
        with pytest.raises(RuntimeError, match="compatibility"):
            doctwill.read_workbook(data, xls_engine="libreoffice")
    assert len(called) == 2
    with pytest.raises(ValueError, match="xls_engine"):
        doctwill.read_workbook(blob, xls_engine="unknown")


@pytest.mark.parametrize(
    "key,limit",
    [("max_rows", 1), ("max_cells", 3), ("max_columns", 2), ("max_value_bytes", 2), ("max_total_bytes", 30)],
)
def test_direct_biff_budgets(key, limit):
    for formula in (False, True):
        with pytest.raises(doctwill.WorkbookLimitError) as exc:
            doctwill.read_workbook(
                small_xls(formula), limits=doctwill.WorkbookLimits(**{key: limit}), xls_engine="native"
            )
        assert exc.value.limit == key


@pytest.mark.parametrize("sep,quote", [(",", True), ("|", True), ("\t", False), ("；", True)])
def test_split_csv_dialect_across_all_boundaries(sep, quote):
    fragments = [
        "007",
        "note",
        "",
        "台灣",
        '"',
        'a""b',
        "1e3",
        "12",
        " ",
        "=SUM(B1:B5)",
        "a,b",
        "22\r\nNext",
        "\t",
        "|",
        "A\0B",
        "😀",
        '  " x "',
    ]
    rng = random.Random(231)
    text = io.StringIO(newline="")
    if quote:
        writer = csv.writer(text, delimiter=sep, lineterminator="\r\n")
        for _ in range(128):
            writer.writerow(rng.choices(fragments, k=rng.randrange(0, 12)))
    else:
        for _ in range(128):
            text.write(sep.join(rng.choices(fragments, k=rng.randrange(0, 12))) + "\r\n")
    s = text.getvalue()
    expected = []
    for i, fields in enumerate(
        csv.reader(
            io.StringIO(s.replace("\0", ""), newline=""),
            delimiter=sep,
            quoting=csv.QUOTE_MINIMAL if quote else csv.QUOTE_NONE,
        ),
        1,
    ):
        cells = [(c, t) for c, t in enumerate(fields, 1) if t.strip()]
        if cells:
            expected.append((i, False, [c for c, t in cells], [t for c, t in cells], None))
    for step in (1, 2, 9, 8192):
        reader = DelimitedReader(sep, quote, 0, 16384, 131072, 131072)
        values = []
        for i in range(0, len(s), step):
            values.extend(reader.feed(s[i : i + step], False, False))
        values.extend(reader.feed("", True, False))
        assert values == expected


def test_csv_types_bom_and_limits():
    body = "sep=;\r\nCode;Qty;AsOf;Flag\r\n007;-32;2024-02-29;false\r\n009;77;2024-03-01;TRUE\r\n"
    for encoding in ("utf-8-sig", "utf-16", "utf-32"):
        with doctwill.read_workbook(body.encode(encoding), filename="data.csv") as w:
            rows = list(w.sheets[0].tables[0].iter_rows())
            assert rows[0].values == ("007", -32, dt.date(2024, 2, 29), False)
            assert rows[1].values == ("009", 77, dt.date(2024, 3, 1), True)
    with pytest.raises(doctwill.WorkbookLimitError) as exc:
        doctwill.read_workbook(
            "ID\n台灣\n".encode(), filename="data.csv", limits=doctwill.WorkbookLimits(max_value_bytes=4)
        )
    assert exc.value.limit == "max_value_bytes"


def test_directory_batch_skips_invalid_members_and_filters(tmp_path):
    (tmp_path / "nested").mkdir()
    (tmp_path / "nested" / "a.txt").write_text("nested")
    (tmp_path / "x.txt").write_text("single")
    (tmp_path / "bad.json").write_text("{")
    loader = doctwill.UnifiedDocumentLoader(ocr_provider=None)
    assert [d.content for d in loader.load_directory(tmp_path, max_workers=2)] == ["nested", "single"]
    assert [d.content for d in loader.load_directory(tmp_path, pattern="*.txt", recursive=False)] == [
        "single"
    ]


KINDS = ["xls", "xls with a formula", "xlsx", "xml"]


def centered_book(kind, rows, merges=()):
    """A workbook of one sheet. A cell in a tuple is centered across the blank cells after it. The number of the
    last cell can come from a formula, for such old workbooks take another way through the reader."""
    out = io.BytesIO()
    cells = [
        (r, c, *(cell if isinstance(cell, tuple) else (cell, None)))
        for r, row in enumerate(rows)
        for c, cell in enumerate(row)
        if cell is not None
    ]
    if kind == "xlsx":
        with pytest.importorskip("xlsxwriter").Workbook(out) as book:
            sheet, style = book.add_worksheet("Stores"), book.add_format({"center_across": True})
            for r, c, value, centered in cells:
                sheet.write(r, c, value, style if centered else None)
            for area in merges:
                sheet.merge_range(*area, rows[area[0]][area[1]])
    elif kind == "xml":
        lines = [""] * len(rows)
        for r, c, value, centered in cells:
            merge = "".join(f' ss:MergeDown="{a[2] - a[0]}"' for a in merges if a[:2] == (r, c))
            data = f'<Data ss:Type="{"String" if isinstance(value, str) else "Number"}">{value}</Data>'
            style = ' ss:StyleID="across"' * bool(centered)
            lines[r] += f'<Cell ss:Index="{c + 1}"{style}{merge}>{data if value != "" else ""}</Cell>'
        out.write(
            (
                '<?xml version="1.0"?><Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" '
                'xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"><Styles><Style ss:ID="across">'
                '<Alignment ss:Horizontal="CenterAcrossSelection"/></Style></Styles><Worksheet ss:Name="Stores"><Table>'
                + "".join(f"<Row>{line}</Row>" for line in lines)
                + "</Table></Worksheet></Workbook>"
            ).encode()
        )
    else:
        xlwt = pytest.importorskip("xlwt")
        book, plain, style = xlwt.Workbook(), xlwt.XFStyle(), xlwt.XFStyle()
        sheet = book.add_sheet("Stores")
        style.alignment.horz = xlwt.Alignment.HORZ_CENTER_ACROSS_SEL
        for r, c, value, centered in cells:
            if kind != "xls" and (r, c) == cells[-1][:2]:
                value = xlwt.Formula(f"{value}*1")
            if not any(area[:2] == (r, c) for area in merges):
                sheet.write(r, c, value, style if centered else plain)
        for top, left, bottom, right in merges:
            sheet.write_merge(top, bottom, left, right, rows[top][left])
        book.save(out)
    return out.getvalue()


@pytest.mark.parametrize("kind", KINDS)
def test_centered_labels_head_their_columns_on_each_level(kind):
    names, halves = ("Bolts", "Nuts", "Rods"), ("in spring", "in fall")
    rows = [["Stock of the year"], [None], ["Town", *halves * 3]]
    for name in names:
        rows[1] += [(name, True), ("", True)]
    rows += [[town, *(r * c for c in range(1, 7))] for r, town in enumerate(("Tainan", "Hualien"), 3)]
    with doctwill.read_workbook(centered_book(kind, rows)) as opened:
        (table,) = opened.sheets[0].tables
        named = [f"{name}/{half}" for name in names for half in halves]
        assert [column.name for column in table.columns] == ["Town", *named]
        assert [title.text for title in table.title_rows] == ["Stock of the year"]
        assert opened.sheets[0].merges == ()


@pytest.mark.parametrize("kind", KINDS)
def test_center_across_selection_labels_do_not_fill_body_cells(kind):
    rows = [["ID", ("Population", True), ("", True)], [None, "Adults", "Children"]]
    rows += [[f"A-{r}", (140, True), ("" if r == 3 else 25, True)] for r in (2, 3, 4)]
    with doctwill.read_workbook(centered_book(kind, rows, [(0, 0, 1, 0)])) as wb:
        sheet = wb.sheets[0]
        assert sheet.merges == ("A1:A2",)
        (table,) = sheet.tables
        assert [c.name for c in table.columns] == ["ID", "Population/Adults", "Population/Children"]
        assert list(table.iter_rows())[1].values == ("A-3", 140, None)


@pytest.mark.parametrize("kind", KINDS)
def test_a_centered_text_heads_only_the_blank_cells_right_after_it(kind):
    """A cell without its alignment ends it, also a blank one, and none behind that belongs to it."""
    rows = [
        [None, ("Bolts", True), ("", True), "", ("", True), None, ("Rods", True), ("", True)],
        ["Town", "in spring", "in fall", "sold", "left", "in all", "in spring", "in fall"],
        ["Tainan", 1, 2, 3, 4, 5, 6, 7],
        ["Hualien", 2, 3, 4, 5, 6, 7, 8],
    ]
    with doctwill.read_workbook(centered_book(kind, rows)) as opened:
        (table,) = opened.sheets[0].tables
        names = [column.name for column in table.columns]
    assert names[:6] == ["Town", "Bolts/in spring", "Bolts/in fall", "sold", "left", "in all"]
    assert names[6:] == ["Rods/in spring", "Rods/in fall"]


@pytest.mark.parametrize("merged", [False, True])
def test_a_label_over_a_few_columns_begins_the_header_below_the_title(merged):
    """With one label only, the row of the title was taken for the header."""
    label = ["Answered"] if merged else [("Answered", True), ("", True)]
    rows = [
        ["Calls of the spring"],
        [None, None, *label],
        ["Agency", "Handled", "by itself", "by an officer", "Ended"],
        ["North", 10, 4, 5, 1],
        ["South", 20, 8, 9, 3],
    ]
    with doctwill.read_workbook(centered_book("xlsx", rows, [(1, 2, 1, 3)] * merged)) as opened:
        (table,) = opened.sheets[0].tables
        assert [title.text for title in table.title_rows] == ["Calls of the spring"]
        assert table.header_rows == (2, 3)
        names = [column.name for column in table.columns]
        assert names == ["Agency", "Handled", "Answered/by itself", "Answered/by an officer", "Ended"]


def test_csv_scan_kinds_and_multiline_stream():
    reader = DelimitedReader(",", True, 0, 256, 131072, 131072)
    entries = [
        "",
        " : Grand total : ",
        "合計：",
        "002",
        "3.0",
        "-22",
        "1950",
        "TRUE",
        "2024/2/29",
        "2023/2/29",
        "2025-1-2T8:00:00.1234",
        "#N/A",
        "1e-6",
    ]
    codes = reader.feed(",".join(entries), True, True)
    assert [[k & 15 for k in cells] for _, cells in codes] == [[2, 2, 1, 5, 3, 4, 6, 7, 1, 8, 11, 1]]
    text = 'ID,Message\r\n1,"' + ("a" * 65521) + '""\r\n二"\r\n2,OK'
    with doctwill.read_workbook(text.encode(), filename="boundary.csv") as book:
        rows = list(book.sheets[0].tables[0].iter_rows())
        assert rows[0].values == (1, "a" * 65521 + '"\r\n二')
        assert rows[1].number == 3


def test_xlsx_scan_and_replay_special_cells(tmp_path):
    openpyxl = pytest.importorskip("openpyxl")
    path = tmp_path / "mixed.xlsx"
    book = openpyxl.Workbook()
    book.active.append(["Index", "Qty", "Due", "Test", "Value", "Formula"])
    book.active.append(["007", -4.25, dt.date(2020, 2, 29), True, "#N/A", "=B2+B2"])
    book.active.append(["008", 0, dt.date(2022, 1, 31), False, "OK", "=B3+B3"])
    book.save(path)
    with doctwill.read_workbook(path, include_formulas=True) as wb:
        rows = list(wb.sheets[0].tables[0].iter_rows())
        assert rows[0].values[:4] == ("007", -4.25, dt.date(2020, 2, 29), True)
        assert str(rows[0].values[4]) == "#N/A"
        assert rows[0].uncached_formulas == {"Formula": "=B2+B2"}
        assert rows[1].values[1:5] == (0, dt.date(2022, 1, 31), False, "OK")
