"""Empty rows and columns that nobody sees on the screen: hidden ones, and ones that are only as thick as a line. They cut
no table into pieces, whether `load()` or `ingest()` reads it. A blank row or column that a person sees still does, and so
does a table with names of its own."""

import io
import re
import zipfile

import doctwill
import pytest

HEAD = ["Stage", "Team", "Plan", "Actual", "Remark"]
STAGES = ["Digging", "Pouring", "Framing", "Roofing", "Wiring", "Paint"]


def cells():
    """A table with an empty line behind each second row and behind the second column, by row and column from 0."""
    rows, columns = [0, 1, 2, 4, 5, 7, 8], [0, 1, 3, 4, 5]
    found = {(0, columns[i]): name for i, name in enumerate(HEAD)}
    for n, stage in enumerate(STAGES):
        values = [stage, f"crew {n}", 1000.5 + n, 2000.25 + n * 7, f"note {n}"]
        found |= {(rows[n + 1], columns[i]): value for i, value in enumerate(values)}
    return found


# The empty lines of that sheet
ROWS, COLUMNS = (3, 6), (2,)


def xlsx(pixels, hidden):
    writer = pytest.importorskip("xlsxwriter")
    file = io.BytesIO()
    with writer.Workbook(file) as book:
        sheet = book.add_worksheet("Site")
        for (row, column), value in cells().items():
            sheet.write(row, column, value)
        for row in ROWS:
            sheet.set_row_pixels(row, pixels, None, {"hidden": hidden})
        for column in COLUMNS:
            sheet.set_column_pixels(column, column, pixels, None, {"hidden": hidden})
    return file.getvalue()


def xls(pixels, hidden):
    book = pytest.importorskip("xlwt").Workbook()
    sheet = book.add_sheet("Site")
    for (row, column), value in cells().items():
        sheet.write(row, column, value)
    for row in ROWS:
        sheet.row(row).height_mismatch = True
        sheet.row(row).height = pixels * 15
        sheet.row(row).hidden = hidden
    for column in COLUMNS:
        sheet.col(column).width = pixels * 256 // 7
        sheet.col(column).hidden = hidden
    file = io.BytesIO()
    book.save(file)
    return file.getvalue()


def ods(pixels, hidden):
    def line(kind, at, lines, content=""):
        look = ' table:visibility="collapse"' if hidden else ' table:style-name="thin"'
        return f"<table:table-{kind}{look if at in lines else ''}>{content}</table:table-{kind}>"

    def cell(value):
        if value is None:
            return "<table:table-cell/>"
        number = f' office:value-type="float" office:value="{value}"' if isinstance(value, float) else ""
        return f"<table:table-cell{number}><text:p>{value}</text:p></table:table-cell>"

    found = cells()
    names = ("office", "text", "table", "style")
    spaces = " ".join(f'xmlns:{name}="urn:oasis:names:tc:opendocument:xmlns:{name}:1.0"' for name in names)
    style = '<style:style style:name="thin" style:family="table-{0}"><style:table-{0}-properties style:{1}="{2}cm"/></style:style>'
    styles = style.format("row", "row-height", pixels / 96 * 2.54) + style.format(
        "column", "column-width", pixels / 96 * 2.54
    )
    columns = "".join(line("column", at, COLUMNS) for at in range(6))
    rows = "".join(
        line("row", at, ROWS, "".join(cell(found.get((at, c))) for c in range(6))) for at in range(9)
    )
    content = (
        f"<office:document-content {spaces}><office:automatic-styles>{styles}</office:automatic-styles><office:body>"
        f'<office:spreadsheet><table:table table:name="Site">{columns}{rows}</table:table></office:spreadsheet>'
        "</office:body></office:document-content>"
    )
    file = io.BytesIO()
    with zipfile.ZipFile(file, "w") as package:
        package.writestr("mimetype", "application/vnd.oasis.opendocument.spreadsheet")
        package.writestr("content.xml", content)
    return file.getvalue()


KINDS = {"xlsx": xlsx, "xls": xls, "ods": ods}


def read(kind, pixels, hidden, folder):
    path = folder / f"site.{kind}"
    path.write_bytes(KINDS[kind](pixels, hidden))
    return doctwill.load(path, include_table_cells=True), [
        c["text"] for r in doctwill.ingest(path) for c in r.chunks
    ]


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize(("pixels", "hidden"), [(20, True), (1, False), (4, False), (7, False)])
def test_empty_lines_that_nobody_sees_as_a_gap_part_no_table(kind, pixels, hidden, tmp_path):
    doc, passages = read(kind, pixels, hidden, tmp_path)
    (table,) = doc.tables
    assert table["headers"][:2] == ["Stage", "Team"] and table["headers"][-1] == "Remark"
    # What nobody sees has no place in the table. An empty column that shows keeps one, because only rows have numbers.
    assert (table["range"], table["rows"], table["columns"]) == ("A1:F9", 7, 5 if hidden else 6)
    by_row = {}
    for cell in table["cells"]:
        by_row.setdefault(cell["row"], []).append(cell["text"])
    assert ["Paint", "crew 5", "1005.5", "2035.25", "note 5"] in [
        [t for t in row if t] for row in by_row.values()
    ]
    # Each value stands in one passage with the names of its column and its row.
    (passage,) = passages
    assert all(word in passage for word in [*HEAD, *STAGES, "note 0", "2035.25"])
    assert passage.count("Actual") == 1


@pytest.mark.parametrize("kind", KINDS)
def test_empty_lines_that_a_person_sees_part_a_table(kind, tmp_path):
    doc, _ = read(kind, 20, False, tmp_path)
    assert [table["range"] for table in doc.tables] == ["A1:B9", "D1:F9"]


@pytest.mark.parametrize("kind", KINDS)
def test_what_a_hidden_line_holds_stays_out(kind, tmp_path, monkeypatch):
    whole = cells()
    kept = {**whole, (3, 0): "LEAK row", (0, 2): "LEAK column", (6, 4): "LEAK value"}
    monkeypatch.setitem(globals(), "cells", lambda: kept)
    doc, passages = read(kind, 20, True, tmp_path)
    assert [table["range"] for table in doc.tables] == ["A1:F9"]
    assert "LEAK" not in doc.content and "LEAK" not in "".join(passages)
    assert doc.metadata["hidden_content"] == {"rows": 2, "columns": 1}
    assert all(str(value) in doc.content for value in whole.values())


def ranges(folder, rows, pixels=3, hidden=False, thin=(), merged=()):
    """The tables of a sheet with these rows. Its empty rows, and the columns `thin`, are lines or do not show.
    `merged` has the ranges that begin in a cell and reach over the next ones."""
    writer = pytest.importorskip("xlsxwriter")
    with writer.Workbook(folder / "lines.xlsx") as book:
        sheet = book.add_worksheet()
        for row, values in enumerate(rows):
            sheet.write_row(row, 0, values)
            if not values:
                sheet.set_row_pixels(row, pixels, None, {"hidden": hidden})
        for area in merged:
            first, _ = re.findall(r"([A-Z])(\d+)", area)
            sheet.merge_range(area, rows[int(first[1]) - 1][ord(first[0]) - 65])
        for column in thin:
            sheet.set_column_pixels(column, column, pixels, None, {"hidden": hidden})
    return [table["range"] for table in doctwill.load(folder / "lines.xlsx").tables]


TOWNS = [["Town", "Rent", "Fuel"], ["Ulm", 1.5, 2.5], ["Bonn", 3.5, 4.5]]


@pytest.mark.parametrize("hidden", [True, False])
def test_a_table_with_names_of_its_own_stays_apart(hidden, tmp_path):
    def read(*rows):
        return ranges(tmp_path, rows, hidden=hidden)

    vote = [
        ["No", "Name", "Vote"],
        *([n, name, "for"] for n, name in enumerate(["Adler", "Busch", "Conti"], 1)),
    ]
    # The same names again, below a title and without one
    assert read(["Item 1: budget"], *vote, [], ["Item 2: roads"], *vote) == ["A1:C5", "A7:C11"]
    assert read(*vote, [], *vote) == ["A1:C4", "A6:C9"]
    # Other names above numbers
    assert read(*TOWNS, [], ["Team", "Wins", "Lost"], ["Reds", 11.5, 5.5]) == ["A1:C3", "A5:C6"]
    # A title above a line, and a note below one
    assert read(["Rents of the city"], [], *TOWNS) == ["A1:A1", "A3:C5"]
    assert read(*TOWNS, [], ["Source: city"]) == ["A1:C3", "A5:A5"]


@pytest.mark.parametrize("hidden", [True, False])
def test_a_title_over_all_columns_with_values_names_none_of_them(hidden, tmp_path):
    names, *rows = [["No", "Town", "Rent", "Fuel"], [1, "Ulm", 1.5, 2.5], [2, "Bonn", 3.5, 4.5]]

    def read(line, *merged):
        found = ranges(tmp_path, [line, [], names, *rows], hidden=hidden, merged=merged)
        passage = next(iter(doctwill.ingest(tmp_path / "lines.xlsx"))).chunks[0]["text"]
        return found, passage.split("\n")[0].split(" › ")[-1]

    title = "Costs of the houses"
    # It begins in the second or the third column, behind the ones that name the rows.
    assert read([None, title], "B1:D1") == (["B1:D1", "A3:D5"], title)
    assert read([None, None, title], "C1:D1") == (["C1:D1", "A3:D5"], title)
    # With another one beside it, or a column that it leaves out, it is the name of a group.
    assert read([None, "House", "Costs"], "C1:D1")[0] == ["A1:D5"]
    assert read([None, "House"], "B1:C1")[0] == ["A1:D5"]
    assert ranges(
        tmp_path,
        [[*[None] * 3, "Costs"], [], ["No", *names], ["a", *rows[0]]],
        hidden=hidden,
        merged=["D1:E1"],
    ) == ["A1:E4"]


@pytest.mark.parametrize("hidden", [True, False])
def test_names_that_come_again_begin_a_table(hidden, tmp_path):
    def read(*rows):
        return ranges(tmp_path, rows, hidden=hidden)

    # All numbers are texts here, and the names stand below the lines of a form.
    names = ["Item", "Code", "This year", "Last year"]
    form = [["Office", "Kiel", "Date", "9 May"], ["I. Results"], names, ["Rents", "2000", "5136,5", "3546,3"]]
    assert read(*form, [], ["II. Income"], names, ["Fees", "2400", "-", "-"]) == ["A1:D4", "A6:D8"]
    assert read(*form, [], ["II. Income"], ["Fees", "2400", "-", "-"]) == ["A1:D7"]
    # Three of four names again, one column further on, above numbers and lines of several numbers
    first = [["Code", "Income", None, "Plan 2025", "New plan"], [6, "Taxes", None, 10.5, 20.5]]
    second = [
        ["Code", "Costs", "Plan 2025", "New plan"],
        [3, "Wages", 30.5, 40.5],
        [None, "Fund", "1,50\n2,50", "3\n4"],
    ]
    assert read(*first, [], *second) == ["A1:E2", "A4:D6"]
    # A list without names says the same words in many rows.
    firms = [[name, "done", "yes", "no"] for name in ("Adler", "Busch", "Conti", "Dorn")]
    assert read(*firms[:2], [], *firms[2:]) == ["A1:D5"]


@pytest.mark.parametrize("hidden", [True, False])
def test_a_table_of_words_stays_apart_from_the_numbers_above(hidden, tmp_path):
    def read(*rows):
        return ranges(tmp_path, rows, hidden=hidden)

    people = [["Name", "City", "Job"], ["Anna", "Kiel", "cook"], ["Ben", "Ulm", "smith"]]
    assert read(*TOWNS, [], *people) == ["A1:C3", "A5:C7"]
    # One row of words, or the same word twice, stands in place of numbers.
    assert read(*TOWNS, [], ["Kiel", "closed", "sold"]) == ["A1:C5"]
    assert read(*TOWNS, [], ["Kiel", "n/a", "n/a"], ["Lahr", "n/a", "n/a"]) == ["A1:C6"]


@pytest.mark.parametrize("hidden", [True, False])
def test_words_between_lines_open_a_part_of_the_table(hidden, tmp_path):
    names, ulm, bonn = TOWNS
    rows = [names, [], ulm, bonn, [], ["South"], [], ulm, [], bonn]
    assert ranges(tmp_path, rows, hidden=hidden) == ["A1:C10"]
    # Words in place of values are no names.
    rows = [names, ulm, bonn, [], ["Kiel", "n/a", "n/a"], ulm, bonn]
    assert ranges(tmp_path, rows, hidden=hidden) == ["A1:C7"]


def test_a_label_in_bold_type_opens_a_part_with_names_of_its_own(tmp_path):
    """A stack of regions with other names in each, where the names are not in bold type but the region is."""

    def read(bold):
        book = pytest.importorskip("xlsxwriter").Workbook(tmp_path / "stack.xlsx")
        sheet, heavy = book.add_worksheet(), book.add_format({"bold": True})
        rows = [
            ["Sector", "Class A", "Class B"],
            ["Farms", 277.5, 235.5],
            ["Mills", 245.5, 215.5],
            [],
            ["Region VII", "Wage I", "Wage II"],
            ["Farms", 286.5, 281.5],
            [],
            ["Region VIII", "Minimum wage"],
            [],
            ["Farms", 253.5],
        ]
        for row, values in enumerate(rows):
            for column, value in enumerate(values):
                sheet.write(
                    row, column, value, heavy if row == 0 or bold and row in (4, 7) and column == 0 else None
                )
            if not values:
                sheet.set_row_pixels(row, 4)
        book.close()
        return [(table["range"], table["headers"]) for table in doctwill.load(tmp_path / "stack.xlsx").tables]

    names = ["Sector", "Class A", "Class B"]
    assert read(True) == [
        ("A1:C3", names),
        ("A5:C6", ["Region VII", "Wage I", "Wage II"]),
        ("A8:B10", ["Region VIII", "Minimum wage"]),
    ]
    # Without that sign, such words stand in place of values.
    assert read(False) == [("A1:C10", names)]


@pytest.mark.parametrize("hidden", [True, False])
def test_names_beside_values_are_those_of_another_table(hidden, tmp_path):
    goals = [
        ["Sector", "Goal", "Done"],
        ["Food", 10.5, 7.5],
        ["Health", 21.5, 15.5],
        ["Water", 31.5, 22.5],
        ["Shelter", 42.5, 30.5],
    ]
    money = [["Appeal", "Asked", "Given"], ["Food", 100.5, 50.5], ["Health", 200.5, 60.5]]

    def beside(first):
        rows = [row + [None] for row in goals]
        for row, more in zip(rows[first:], money, strict=False):
            row += more
        return ranges(tmp_path, rows, hidden=hidden, thin=[3])

    assert beside(2) == ["A1:C5", "E3:G5"]
    # Names in the same row are those of one table.
    assert beside(0) == ["A1:G5"]


@pytest.mark.parametrize("hidden", [True, False])
def test_a_label_and_its_value_beside_names_begin_another_table(hidden, tmp_path):
    towns = [["Town", "Rent", "Fuel"], ["Ulm", 1.5, 2.5], ["Bonn", 3.5, 4.5], ["Kiel", 5.5, 6.5]]
    # Names that say the same, with their numbers below
    lots = [[None, "Lot", "Lot"], [None, 1, 2], ["Row 1", 0.5, 0.25], ["Row 2", 1.5, 2.25]]
    form = [["Correction factor", -0.95], ["Foot length", 4], ["Conversion", 20], ["measured in May"]]

    def beside(left, right):
        rows = [[*a, *[None] * (3 - len(a)), None, *b] for a, b in zip(left, right, strict=True)]
        return ranges(tmp_path, rows, hidden=hidden, thin=[3])

    assert beside(towns, form) == ["A1:C4", "E1:F4"]
    assert beside(lots, form) == ["A1:C4", "E1:F4"]
    assert beside(form, towns) == ["A1:B4", "E1:G4"]
    # A year or a number can be a name, and a table without names goes on in the same rows.
    assert beside(towns, [["Fees", 2025], ["low", 7.5], ["high", 8.5], ["low", 9.5]]) == ["A1:F4"]
    assert beside(towns, [[0.5, 1.5], [7.5, 6.5], [8.5, 9.5], [9.5, 4.5]]) == ["A1:F4"]
    assert beside(towns, [["Fees", 0.5], [7.5, 6.5], [8.5, 9.5], [9.5, 4.5]]) == ["A1:F4"]
    words = [
        ["Ulm", "south", "red"],
        ["Bonn", "west", "red"],
        ["Kiel", "north", "blue"],
        ["Trier", "west", "red"],
    ]
    assert beside(words, [["low", 0.5], ["high", 6.5], ["low", 9.5], ["high", 4.5]]) == ["A1:F4"]


def test_thin_lines_side_by_side_make_a_gap(tmp_path):
    def lines(count):
        rows = [["North", "Rent", "Fuel"], *[[]] * count, ["South", "Rent", "Fuel"]]
        return ranges(tmp_path, rows)

    # 3 pixels each. Three of them are higher than the smallest print: one blank row, after which a table can go on.
    assert lines(2) == ["A1:C4"]
    assert lines(3) == ["A1:C5"]
    assert lines(6) == ["A1:C1", "A8:C8"]


def test_rows_that_the_sheet_leaves_out_are_hidden(tmp_path):
    """`zeroHeight` says that a row without an entry of its own does not show."""
    writer = pytest.importorskip("xlsxwriter")

    def read(folded):
        with writer.Workbook(tmp_path / "zero.xlsx") as book:
            sheet = book.add_worksheet()
            sheet.set_default_row(hide_unused_rows=folded)
            for row in (0, 1, 2, 7, 8):
                sheet.write_row(row, 0, [f"item {row}", row * 1.5, row * 2.5])
        return [table["range"] for table in doctwill.load(tmp_path / "zero.xlsx").tables]

    assert read(False) == ["A1:C3", "A8:C9"]
    assert read(True) == ["A1:C9"]
