"""An empty row parts two tables. It does not where the lines between the columns go on through it."""

import zipfile

import doctwill
import pytest

NAMES = ["Stage", "Team", "Plan", "Actual"]
ABOVE = [["Digging", "crew 1", 1000.5, 990.25], ["Pouring", "crew 2", 1200.5, 1210.25]]
BELOW = [["Roofing", "crew 3", 700.5, 705.25], ["Painting", "crew 4", 800.5, 812.25]]
GRID = "left right top bottom"


@pytest.fixture(params=["xlsx", "xls", "ods"])
def workbook(request, tmp_path):
    """Writes a workbook with some rows. Each column says on which sides its cells have lines, also
    the empty ones. One such word holds for all columns. `bold` are the rows in bold type, counted from 1."""

    def write(rows, *sides, bold=()):
        path = tmp_path / f"site.{request.param}"
        width = max(map(len, rows))
        rows = [[*row, *[None] * (width - len(row))] for row in rows]
        sides = [side.split() for side in sides or [""]]
        sides *= width // len(sides)
        {"xlsx": xlsx, "xls": xls, "ods": ods}[request.param](path, rows, sides, bold)
        return path

    return write


def xlsx(path, rows, sides, bold):
    writer = pytest.importorskip("xlsxwriter")
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet("Site")
        looks = [
            [book.add_format({"bold": heavy, **dict.fromkeys(side, 1)}) for side in sides] for heavy in (0, 1)
        ]
        for at, row in enumerate(rows):
            for column, (value, look) in enumerate(zip(row, looks[at + 1 in bold], strict=True)):
                if value is None:
                    sheet.write_blank(at, column, None, look)
                else:
                    sheet.write(at, column, value, look)


def xls(path, rows, sides, bold):
    writer = pytest.importorskip("xlwt")
    book = writer.Workbook()
    sheet = book.add_sheet("Site")
    lines = [", ".join(f"{line} thin" for line in side) for side in sides]
    fonts = ["", "font: bold on; "]
    looks = [[writer.easyxf(font + (f"borders: {line}" if line else "")) for line in lines] for font in fonts]
    for at, row in enumerate(rows):
        for column, (value, look) in enumerate(zip(row, looks[at + 1 in bold], strict=True)):
            sheet.write(at, column, value, look)
    book.save(str(path))


def ods(path, rows, sides, bold):
    def cell(column, value, heavy):
        look = f'<table:table-cell table:style-name="look{column}{"b" * heavy}"'
        if value is None:
            return look + "/>"
        number = (
            f' office:value-type="float" office:value="{value}"' if isinstance(value, float | int) else ""
        )
        return f"{look}{number}><text:p>{value}</text:p></table:table-cell>"

    looks = ""
    for column, side in enumerate(sides):
        lines = "".join(f' fo:border-{line}="0.06pt solid #000000"' for line in side)
        for end, font in ("", ""), ("b", '<style:text-properties fo:font-weight="bold"/>'):
            looks += f'<style:style style:name="look{column}{end}" style:family="table-cell">'
            looks += f"<style:table-cell-properties{lines}/>{font}</style:style>"
    names = {
        "office": "office",
        "table": "table",
        "text": "text",
        "style": "style",
        "fo": "xsl-fo-compatible",
    }
    spaces = "".join(
        f' xmlns:{key}="urn:oasis:names:tc:opendocument:xmlns:{name}:1.0"' for key, name in names.items()
    )
    rows = [
        "".join(cell(column, value, at in bold) for column, value in enumerate(row))
        for at, row in enumerate(rows, 1)
    ]
    body = "".join(f"<table:table-row>{row}</table:table-row>" for row in rows)
    with zipfile.ZipFile(path, "w") as package:
        package.writestr("mimetype", "application/vnd.oasis.opendocument.spreadsheet")
        package.writestr(
            "content.xml",
            f"<office:document-content{spaces}><office:automatic-styles>{looks}</office:automatic-styles>"
            f'<office:body><office:spreadsheet><table:table table:name="Site">{body}'
            "</table:table></office:spreadsheet></office:body></office:document-content>",
        )


def tables(path):
    return [table["range"] for table in doctwill.load(path).tables]


def name_of(path, text):
    """The name that load() gives to the column of a value. All passages with the value hold its words too."""
    doc = doctwill.load(path, include_table_cells=True)
    (name,) = [t["headers"][c["column"] - 1] for t in doc.tables for c in t["cells"] if c["text"] == text]
    (item,) = doctwill.ingest(path)
    assert item.status == "ok", item.warnings
    passages = [chunk["text"] for chunk in item.chunks if text in chunk["text"]]
    assert passages and all(word in passage for passage in passages for word in name.split(" / "))
    return name


@pytest.mark.parametrize("empty", [1, 2, 4])
def test_a_table_goes_on_where_its_frame_goes_on_through_empty_rows(workbook, empty):
    path = workbook([NAMES, *ABOVE, *[[]] * empty, *BELOW], GRID)
    last = 5 + empty
    assert tables(path) == [f"A1:D{last}"]
    doc = doctwill.load(path, include_table_cells=True)
    (table,) = doc.tables
    # The empty rows take no place. Each other row still says where it stands.
    assert table["rows"] == 5 and table["headers"] == NAMES
    rows = [block["source"]["row"] for block in doc.blocks if block["kind"].startswith("table")]
    assert rows == [1, 2, 3, last - 1, last]
    assert name_of(path, "812.25") == "Actual"
    assert name_of(path, "crew 4") == "Team"


def test_without_a_frame_the_empty_rows_part_two_tables(workbook):
    assert tables(workbook([NAMES, *ABOVE, [], [], *BELOW])) == ["A1:D3", "A6:D7"]


def test_five_empty_rows_part_two_tables_also_in_a_frame(workbook):
    assert tables(workbook([NAMES, *ABOVE, *[[]] * 5, *BELOW], GRID)) == ["A1:D3", "A9:D10"]


def test_lines_above_and_below_the_cells_are_no_grid(workbook):
    # Such lines end a table. They do not say that it goes on.
    path = workbook([NAMES, *ABOVE, [], [], *BELOW], "top bottom")
    assert tables(path) == ["A1:D3", "A6:D7"]


def test_a_line_on_one_side_of_the_cells_is_enough(workbook):
    assert tables(workbook([NAMES, *ABOVE, [], [], *BELOW], "left")) == ["A1:D7"]


def test_the_lines_around_a_table_do_not_say_that_it_goes_on(workbook):
    # One box can hold two tables. Only the lines between the columns belong to one of them.
    rows = [[row[0], *row[2:]] for row in (NAMES, *ABOVE, [None] * 4, [None] * 4, *BELOW)]
    assert tables(workbook(rows, "left", "", "right")) == ["A1:C3", "A6:C7"]
    assert tables(workbook(rows, "left right", "", "right")) == ["A1:C7"]


def test_a_label_alone_in_a_row_belongs_to_the_grid_that_goes_on_below_it(workbook):
    path = workbook([NAMES, *ABOVE, [], ["Second half"], [], *BELOW], GRID)
    assert tables(path) == ["A1:D8"]
    assert name_of(path, "812.25") == "Actual"


def test_the_lines_around_one_column_join_no_texts(workbook):
    path = workbook(
        [["Read this first."], [], ["The figures are provisional."], ["Totals are rounded."]], GRID
    )
    assert tables(path) == ["A1:A1", "A3:A4"]


def test_a_table_with_names_of_its_own_stays_apart_in_the_same_frame(workbook):
    other = [
        ["Room", "Floor", "Height", "Width"],
        ["Kitchen", "ground", 2.4, 3.6],
        ["Bath", "first", 2.3, 1.9],
    ]
    path = workbook([NAMES, *ABOVE, [], *other], GRID)
    assert tables(path) == ["A1:D3", "A5:D7"]
    assert name_of(path, "3.6") == "Width"


def test_names_that_a_framed_row_parts_from_their_values_stay_with_them(workbook):
    other = [
        ["Room", "Floor", "Height", "Width"],
        [],
        ["Kitchen", "ground", 2.4, 3.6],
        ["Bath", "first", 2.3, 1.9],
    ]
    path = workbook([NAMES, *ABOVE, [], *other], GRID)
    assert tables(path) == ["A1:D3", "A5:D8"]
    assert name_of(path, "3.6") == "Width"


def test_a_framed_row_parts_no_header(workbook):
    outer, inner = ["Work", "People", "Cost", "Cost"], ["Stage", "Team", "EUR", "USD"]
    path = workbook([outer, [], inner, [], *ABOVE, *BELOW], GRID)
    assert tables(path) == ["A1:D8"]
    assert name_of(path, "1000.5") == "Cost / EUR"


@pytest.mark.parametrize("empty", [1, 2, 4])
@pytest.mark.parametrize("people", [1, 5, 9])
@pytest.mark.parametrize("bold", [False, True])
def test_a_table_of_words_does_not_name_the_values_of_the_next_one(workbook, empty, people, bold):
    # All of the first table are words, and so are names. They are more than one row.
    above = [["Name", "Role", "Town", "Phone"]]
    above += [[f"person {n}", f"role {n}", f"town {n}", f"phone {n}"] for n in range(people)]
    below = [
        ["Room", "Floor", "Height", "Width"],
        ["Kitchen", "ground", 2.4, 3.6],
        ["Bath", "first", 2.3, 1.9],
    ]
    first = people + empty + 2
    path = workbook([*above, *[[]] * empty, *below], GRID, bold={1, first} if bold else ())
    assert tables(path) == [f"A1:D{people + 1}", f"A{first}:D{first + 2}"]
    assert name_of(path, "3.6") == "Width" and name_of(path, "ground") == "Floor"


def test_a_bold_row_names_a_table_of_words_behind_another_one(workbook):
    people = [["Name", "Role"], ["Ann", "cook"], ["Bob", "driver"], ["Cid", "nurse"]]
    path = workbook([*people, [], ["Item", "Shelf"], ["rope", "left"], ["saw", "right"]], GRID, bold={1, 6})
    assert tables(path) == ["A1:B4", "A6:B8"]
    assert name_of(path, "right") == "Shelf"


@pytest.mark.parametrize("bold", [False, True])
def test_names_that_end_with_a_colon_begin_a_table_of_their_own(workbook, bold):
    # No value stands beside these labels.
    names = ["Room:", "Floor:", "Height:", "Width:"]
    below = [names, ["Kitchen", "ground", 2.4, 3.6], ["Bath", "first", 2.3, 1.9], ["Hall", "first", 2.5, 1.4]]
    path = workbook([NAMES, *ABOVE, [], *below], GRID, bold={1, 5} if bold else ())
    assert tables(path) == ["A1:D3", "A5:D8"]
    assert name_of(path, "2.4") == "Height:"


def test_bold_names_with_empty_cells_between_them_begin_a_table_of_their_own(workbook):
    below = [["Room", None, "Height"], ["Kitchen", "ground", 2.4, 3.6], ["Bath", "first", 2.3, 1.9]]
    path = workbook([NAMES, *ABOVE, [], *below], GRID, bold={1, 5})
    assert tables(path) == ["A1:D3", "A5:D7"]


def test_plain_names_with_empty_cells_between_them_begin_a_table_of_their_own(workbook):
    below = [["Room", None, "Height"], ["Kitchen", "ground", 2.4, 3.6], ["Bath", "first", 2.3, 1.9]]
    path = workbook([NAMES, *ABOVE, [], *below], GRID)
    assert tables(path) == ["A1:D3", "A5:D7"]
    assert name_of(path, "2.4") == "Height"


@pytest.mark.parametrize("empty", [1, 2, 4])
def test_words_above_codes_name_a_table_of_their_own(workbook, empty):
    # Nothing but the words tells: none of the names has a digit, and each cell below them has one.
    people = [["Name", "Role", "Town"], *([f"person {n}", f"role {n}", f"town {n}"] for n in range(5))]
    items = [["Item", "Shelf", "Colour"], *([f"item {n}", f"shelf {n}", f"colour {n}"] for n in range(5))]
    first = 7 + empty
    path = workbook([*people, *[[]] * empty, *items], GRID)
    assert tables(path) == ["A1:C6", f"A{first}:C{first + 5}"]
    assert name_of(path, "shelf 3") == "Shelf"


@pytest.mark.parametrize(
    "row",
    [
        ["person 7", "role 7", "town 7"],  # codes as in the rows below
        ["Ann", "role 7", "Leeds"],  # one code among words
        ["Ann", "none", "Leeds"],  # a word that this column holds already
    ],
)
def test_a_row_like_the_others_names_nothing(workbook, row):
    people = [["Name", "Role", "Town"], *([f"person {n}", f"role {n}", f"town {n}"] for n in range(5))]
    more = [[f"person {n}", f"role {n}", f"town {n}"] for n in range(8, 12)]
    path = workbook([*people, ["Bob", "none", "Hull"], [], [], row, *more], GRID)
    assert tables(path) == ["A1:C14"]
    assert name_of(path, "role 9") == "Role"


@pytest.mark.parametrize("bold", [False, True])
@pytest.mark.parametrize("empty", [1, 2])
def test_each_month_of_a_calendar_is_a_table(workbook, bold, empty):
    days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    rows, heads = [], []
    for month, start in ("March", 6), ("April", 2), ("May", 4):
        heads.append(len(rows) + 1)
        rows += [[2026, month], days]
        weeks = [
            [d if 0 < d < 31 else None for d in range(w - start, w - start + 7)] for w in (1, 8, 15, 22, 29)
        ]
        for n, week in enumerate(weeks):
            rows += [week, [None, None, f"{month} walk {n}", f"{month} talk {n}"]]
        rows += [[] for _ in range(empty)]
    path = workbook(rows, GRID, bold={row for head in heads for row in (head, head + 1)} if bold else ())
    found = tables(path)
    assert [int(range.split(":")[0][1:]) for range in found] == heads, found
    assert name_of(path, "April walk 2") == "Wed" and name_of(path, "May talk 3") == "Thu"


def test_the_last_week_of_a_month_does_not_name_the_next_one(workbook):
    days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    march = [
        [2026, "March"],
        days,
        [*range(16, 23)],
        [None, "a walk"],
        [*range(23, 30)],
        [],
        [30, 31, "Notes:"],
    ]
    april = [[2027, "April"], days, [*range(6, 13)], [None, "a talk"], [*range(13, 20)], [None, "a meal"]]
    path = workbook([*march, [], *april], GRID)
    assert tables(path) == ["A1:G7", "A9:G14"]
    assert name_of(path, "a meal") == "Tue"
