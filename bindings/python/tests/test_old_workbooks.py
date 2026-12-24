"""read_workbook() reads the workbooks of Excel 2 to 2003 as it reads the new ones, and starts no other program for them.

The records are made here from their published description (MS-XLS), since no program at hand writes them all."""

import datetime as dt
import json
import struct
import subprocess

import doctwill
import pytest
from test_damaged_xls import atom, before_excel_5, compound, packed, png, shape, wages, workbook

BOF, EOF, DIRECTORY, FORMAT, XF = 0x0809, 0x000A, 0x0085, 0x041E, 0x00E0
# The looks of cells, by their number
PLAIN, DAY, SILENT, PRICE, OVER = range(5)
CODES = ["General", "yyyy\\-mm\\-dd", ";;;", "#,##0.00", "General"]
ERRORS = {"#DIV/0!": 0x07, "#N/A": 0x2A}


@pytest.fixture(autouse=True)
def alone(monkeypatch):
    monkeypatch.setattr(subprocess, "Popen", lambda *_, **__: pytest.fail("another program was started"))


def text(value, size="<H"):
    return struct.pack(size, len(value)) + b"\1" + value.encode("utf-16-le")


def cell(row, column, value, look=PLAIN, page=None):
    """A constant. Before Excel 97 a text has the letters of a code page."""
    place = struct.pack("<HHH", row, column, look)
    if isinstance(value, bool):
        return (0x0205, place + bytes([value, 0]))
    if isinstance(value, str):
        raw = value.encode(page) if page else b""
        return (0x0204, place + (struct.pack("<H", len(raw)) + raw if page else text(value)))
    return (0x0203, place + struct.pack("<d", value))


def rows(values, first=0, page=None):
    return [
        cell(r, c, value, page=page)
        for r, line in enumerate(values, first)
        for c, value in enumerate(line)
        if value is not None
    ]


def formula(row, column, result, *tokens, look=PLAIN, extra=b""):
    """A formula with the result that the file stores for it."""
    said = isinstance(result, str) and result not in ERRORS and result
    if isinstance(result, bool):
        value = bytes([1, 0, result, 0, 0, 0, 0xFF, 0xFF])
    elif result in ERRORS:
        value = bytes([2, 0, ERRORS[result], 0, 0, 0, 0xFF, 0xFF])
    elif isinstance(result, str):
        value = bytes([0 if result else 3, 0, 0, 0, 0, 0, 0xFF, 0xFF])
    else:
        value = struct.pack("<d", result)
    body = b"".join(tokens)
    head = struct.pack("<HHH", row, column, look) + value + bytes(6)
    return [(0x0006, head + struct.pack("<H", len(body)) + body + extra)] + (
        [(0x0207, text(result))] if said else []
    )


def ref(row, column):
    return b"\x44" + struct.pack("<HH", row, column | 0xC000)


def area(top, bottom, left, right):
    return b"\x25" + struct.pack("<4H", top, bottom, left | 0xC000, right | 0xC000)


def near(rows, columns):
    """A cell as far away as this, as formulas that cells share have it."""
    return b"\x4c" + struct.pack("<HH", rows & 0xFFFF, columns & 0xFF | 0xC000)


def quoted(word):
    return b"\x17" + bytes([len(word), 0]) + word.encode()


def whole(number):
    return b"\x1e" + struct.pack("<H", number)


ADD, TIMES, OVER_, JOIN, MORE, SUM = b"\3", b"\5", b"\6", b"\x08", b"\x0d", b"\x19\x10\0\0"


def elsewhere(place, row, column):
    """A cell of the sheet that stands at this place of the list of sheets that formulas name."""
    return b"\x5a" + struct.pack("<HHH", place, row, column | 0xC000)


def across(place, top, bottom, left, right):
    return b"\x3b" + struct.pack("<5H", place, top, bottom, left | 0xC000, right | 0xC000)


def places(*sheets):
    """The list of the sheets of this workbook that formulas name."""
    entries = b"".join(struct.pack("<3H", 0, sheet, sheet) for sheet in sheets)
    return [
        (0x01AE, struct.pack("<HH", 2, 0x0401)),
        (0x0017, struct.pack("<H", len(sheets)) + entries),
    ]


def book(*sheets, codes=CODES, more=(), early=False, page=1200, tail=()):
    """A workbook of these sheets: the name, how it hides (1 hidden, 2 very hidden) and the records of each. A chart
    brings its own first and last record. `early` makes it one of Excel 95, with names in a code page."""
    version = 0x0500 if early else 0x0600
    records = [
        (BOF, struct.pack("<HHHHII", version, 5, 0, 0, 0, 0)),
        (0x0042, struct.pack("<H", page)),
        *more,
    ]
    for n, code in enumerate(codes):
        body = bytes([len(code)]) + code.encode() if early else text(code)
        records.append((FORMAT, struct.pack("<H", 164 + n) + body))
    for n in range(len(codes)):
        across = 6 if n == OVER else 0
        records.append((XF, struct.pack("<HHHB", 0, 164 + n, 0, across) + bytes(13)))
    for name, state, body in sheets:
        own = name.encode(f"cp{page}") if early else name.encode("utf-16-le")
        size = bytes([len(own)]) if early else bytes([len(name), 1])
        kind = 2 if body and body[0][0] == BOF else 0
        records.append((DIRECTORY, struct.pack("<IBB", 0, state, kind) + size + own))
    records += [*tail, (EOF, b"")]
    for _, _, body in sheets:
        if not body or body[0][0] != BOF:
            body = [(BOF, struct.pack("<HHHHII", version, 0x10, 0, 0, 0, 0)), *body, (EOF, b"")]
        records += body
    return workbook(records, "Book" if early else "Workbook")


def read(data, **options):
    return doctwill.read_workbook(data, filename="old.xls", include_formulas=True, **options)


def values(sheet):
    return [tuple(row.values) for table in sheet.tables for row in table.iter_rows()]


STOCK = [["Part", "Price", "Count"], ["Bolt", 2.5, 4], ["Nut", 0.5, 30]]


def test_a_formula_has_the_value_that_the_file_stores():
    lines = [*rows(STOCK), *rows([[None] * 3 + ["Sum", "Label", "Enough", "Share", "Due", "Empty"]])]
    for r, (total, share) in enumerate(((10, "#DIV/0!"), (15, 0.25)), 1):
        lines += formula(r, 3, total, ref(r, 1), ref(r, 2), TIMES, look=PRICE)
        lines += formula(r, 4, f"Part {STOCK[r][0]}", quoted("Part "), ref(r, 0), JOIN)
        lines += formula(r, 5, r == 2, ref(r, 2), whole(10), MORE)
        lines += formula(r, 6, share, ref(r, 1), whole(0), OVER_)
        lines += formula(r, 7, 45000 + r, whole(45000), whole(r), ADD, look=DAY)
        lines += formula(r, 8, "", quoted(""))
    data = book(("Lager", 0, lines))
    for engine in ("auto", "native"):
        with read(data, xls_engine=engine) as found:
            (sheet,) = found.sheets
            (table,) = sheet.tables
            first, second = table.iter_rows()
            assert first.values[3:6] == (10, "Part Bolt", False) and str(first.values[6]) == "#DIV/0!"
            assert first.values[7:] == (dt.date(2023, 3, 16), None)
            assert second.values[3:7] == (15, "Part Nut", True, 0.25)
            assert not first.uncached_formulas and not second.uncached_formulas
            assert table.columns[3].number_format == "#,##0.00"
            formulas = {place: sheet.formulas[place] for place in ("D2", "E2", "F2", "G2", "H2")}
            assert formulas == {
                "D2": "=B2*C2",
                "E2": '="Part "&A2',
                "F2": "=C2>10",
                "G2": "=B2/0",
                "H2": "=45000+1",
            }
    with doctwill.read_workbook(data) as found:
        assert found.sheets[0].formulas == {}


def test_cells_share_formulas():
    """One formula for several cells, one for a range, and a table of what a formula gives for other inputs."""
    lines = rows([[*STOCK[0], "Sum", "Twice"], *STOCK[1:], ["Pin", 1, 7]])
    shared = near(0, -2) + near(0, -1) + TIMES
    own = b"\x01" + struct.pack("<HH", 1, 3)
    lines += formula(1, 3, 10, own)
    lines.append((0x04BC, struct.pack("<HHBBBBH", 1, 3, 3, 3, 0, 3, len(shared)) + shared))
    lines += formula(2, 3, 15, own) + formula(3, 3, 7, own)
    twice = area(1, 3, 3, 3) + whole(2) + TIMES
    for r, value in ((1, 20), (2, 30), (3, 14)):
        lines += formula(r, 4, value, b"\x01" + struct.pack("<HH", 1, 4))
        if r == 1:
            lines.append((0x0221, struct.pack("<HHBBHIH", 1, 3, 4, 4, 0, 0, len(twice)) + twice))
    with read(book(("Lager", 0, lines))) as found:
        (sheet,) = found.sheets
        assert [row[3:] for row in values(sheet)] == [(10, 20), (15, 30), (7, 14)]
        assert [sheet.formulas[f"D{r}"] for r in (2, 3, 4)] == ["=B2*C2", "=B3*C3", "=B4*C4"]
        assert sheet.formulas["E2"] == "=D2:D4*2"


def test_formulas_name_other_sheets_names_and_files():
    def named(name, *tokens, sheet=0):
        body = b"".join(tokens)
        head = struct.pack("<HBBHHHBBBB", 0, 0, len(name), len(body), 0, sheet, 0, 0, 0, 0)
        return (0x0018, head + b"\0" + name.encode() + body)

    links = [
        (0x01AE, struct.pack("<HH", 2, 0x0401)),
        (0x01AE, struct.pack("<H", 1) + text("\1\1C\3prices.xls") + text("List")),
        (0x01AE, struct.pack("<H", 0) + text("FEED\3rates")),
        (0x0023, struct.pack("<HI", 0, 0) + b"\6\0EURUSD"),
        (0x0017, struct.pack("<H", 3) + struct.pack("<HhhHhhHhh", 0, 1, 1, 1, 0, 0, 2, -2, -2)),
        named("Rate", b"\x1e\x02\0"),
        named("Local", b"\x1e\x03\0", sheet=2),
    ]
    lines = [
        *rows(STOCK),
        *formula(1, 3, 8, elsewhere(0, 1, 0)),
        *formula(2, 3, 9, elsewhere(1, 4, 2)),
        *formula(1, 4, 2, b"\x43" + struct.pack("<HH", 1, 0)),
        *formula(2, 4, 3, b"\x43" + struct.pack("<HH", 2, 0)),
        *formula(1, 5, 31, b"\x59" + struct.pack("<HHH", 2, 1, 0)),
    ]
    data = book(("Lager", 0, lines), ("My Data", 0, rows([["A"], [8]])), tail=links)
    with read(data) as found:
        assert found.sheets[0].formulas == {
            "D2": "='My Data'!A2",
            "D3": "=[prices.xls]List!C5",
            "E2": "=Rate",
            "E3": "='My Data'!Local",
            "F2": "=FEED|rates!EURUSD",
        }


def test_what_is_hidden_says_so():
    lines = [
        *rows([["Part", "Price", "Count", "Inner"], *[[f"Bolt {r}", r, r * 2, r * 3] for r in range(1, 5)]]),
        *formula(5, 1, 10, area(1, 4, 1, 1), SUM),
        cell(5, 0, "secret", SILENT),
        (0x0208, struct.pack("<HHHHHHHH", 2, 0, 4, 255, 0, 0, 0x20, 15)),
        (0x007D, struct.pack("<HHHHHH", 3, 3, 0, 0, 1, 0)),
    ]
    sheets = [("Shown", 0, lines), ("Closed", 1, rows(STOCK)), ("Deep", 2, rows(STOCK))]
    with read(book(*sheets)) as found:
        assert [(s.name, s.state) for s in found.sheets] == [
            ("Shown", "visible"),
            ("Closed", "hidden"),
            ("Deep", "veryHidden"),
        ]
        shown = found.sheets[0]
        assert shown.hidden_rows == (3,) and shown.hidden_columns == ("D",)
        (table,) = shown.tables
        assert [row.hidden for row in table.iter_rows()] == [False, True, False, False, False]
    # Rows can be hidden unless they say otherwise. Those with cells and those with a record of their own are told.
    lines = [
        (0x0225, struct.pack("<HH", 2, 0)),
        *[(0x0208, struct.pack("<8H", r, 0, 4, 255, 0, 0, hidden, 15)) for r, hidden in ((0, 0), (4, 0x20))],
        *rows(STOCK),
        cell(7, 0, "Pin"),
    ]
    for more in ([], formula(1, 3, 10, whole(10))):
        with read(book(("Lager", 0, [*lines, *more]))) as found:
            assert found.sheets[0].hidden_rows == (2, 3, 5, 8)


def note(row, column, number, words, author="Ann"):
    """The object of a note, its text, and the cell that it belongs to."""
    return [
        (0x005D, struct.pack("<HHHHH16x", 0x15, 0x12, 0x19, number, 0)),
        (0x01B6, struct.pack("<HHHHHHHI", 0, 0, 0, 0, 0, len(words), 16, 0)),
        (0x003C, b"\1" + words.encode("utf-16-le")),
        (0x003C, bytes(16)),
        (0x001C, struct.pack("<HHHH", row, column, 0, number) + text(author) + b"\0"),
    ]


def test_cells_show_where_the_file_has_no_looks(tmp_path):
    """Some programs write no table of looks. Then every cell is usual. In a table with a gap nobody knows."""

    def said(data):
        path = tmp_path / "stock.xls"
        path.write_bytes(data)
        return "".join(chunk.text for chunk in doctwill.iter_spreadsheet_chunks(path))

    lines = [*rows(STOCK), *formula(1, 3, 10, whole(10))]
    assert "Bolt" in said(book(("Lager", 0, lines), codes=()))
    stream = [(0x0409, struct.pack("<3H", 0, 0x10, 0))]
    stream += [(0x0443, bytes([0, look, 0xF5, 0xFF]) + bytes(8)) for look in (0, 7)]
    place = struct.Struct("<HHH")
    stream += [
        (0x0204, place.pack(r, 0, r // 2) + b"\4\0" + word)
        for r, word in enumerate((b"Part", b"Bolt", b"Rust"))
    ]
    stream += [(0x0406, place.pack(1, 1, 0) + struct.pack("<dHH", 8, 0, 3) + whole(8)), (EOF, b"")]
    with read(packed(stream)) as found:
        assert values(found.sheets[0]) == [("Bolt", 8), ("Rust", None)]
    assert "Bolt" in said(packed(stream)) and "Rust" not in said(packed(stream))


def test_notes_and_links_stand_with_their_cells():
    def link(row, column, *parts):
        head = struct.pack("<4H", row, row, column, column)
        return (0x01B8, head + bytes.fromhex("d0c9ea79f9bace118c8200aa004ba90b") + b"".join(parts))

    def ended(word):
        return struct.pack("<I", len(word) + 1) + (word + "\0").encode("utf-16-le")

    address = bytes.fromhex("e0c9ea79f9bace118c8200aa004ba90b")
    target = "https://example.org/parts?a=1&b=2"
    raw = (target + "\0").encode("utf-16-le")
    lines = [
        *rows(STOCK),
        *formula(1, 3, 10, ref(1, 1), ref(1, 2), TIMES),
        link(1, 0, struct.pack("<II", 2, 3), address, struct.pack("<I", len(raw)), raw),
        link(2, 0, struct.pack("<II", 2, 8), ended("'My Data'!A2")),
        *note(2, 1, 1, "Cheaper in spring"),
        *note(1, 2, 2, "Сосчитано"),
    ]
    with read(book(("Lager", 0, lines), ("My Data", 0, rows([["A"], [8]])))) as found:
        sheet = found.sheets[0]
        assert sheet.links == {"A2": target, "A3": "#'My Data'!A2"}
        assert sheet.comments == {"B3": "Cheaper in spring", "C2": "Сосчитано"}


def test_dates_are_counted_from_1904():
    lines = [
        *rows([["Day", "Next"]]),
        cell(1, 0, 43538, DAY),
        *formula(1, 1, 43539, ref(1, 0), whole(1), ADD, look=DAY),
    ]
    with read(book(("Tage", 0, lines), more=[(0x0022, b"\1\0")])) as found:
        assert values(found.sheets[0]) == [(dt.date(2023, 3, 15), dt.date(2023, 3, 16))]


@pytest.mark.parametrize(
    ("page", "words"),
    [
        (1251, ["Деталь", "Болт", "Склад"]),
        (1255, ["חלק", "בורג", "מחסן"]),
        (932, ["部品", "ボルト", "倉庫"]),
        (936, ["零件", "螺丝", "仓库"]),
        (1250, ["Część", "Śruba", "Skład"]),
    ],
)
def test_texts_before_excel_97_have_the_letters_of_their_page(page, words):
    head, part, name = words
    lines = rows([[head, "N"], [part, 4]], page=f"cp{page}")
    lines += formula(1, 2, 8, b"\x44" + struct.pack("<HB", 0xC001, 1), whole(2), TIMES)
    with read(book((name, 0, lines), early=True, page=page)) as found:
        (sheet,) = found.sheets
        assert sheet.name == name and sheet.formulas == {"C2": "=B2*2"}
        assert [column.name for column in sheet.tables[0].columns][:2] == [head, "N"]
        assert values(sheet) == [(part, 4, 8)]


@pytest.mark.parametrize("version", [2, 3, 4])
def test_the_first_versions_of_excel_are_read(version):
    with read(before_excel_5(version, flat=[2], narrow=[1])) as found:
        (sheet,) = found.sheets
        assert sheet.hidden_rows == (3,) and sheet.hidden_columns == ("B",)
        assert values(sheet) == [("Pump", 12.5, 4), ("Valve", 777.25, 5), ("Pipe", 3, 6)]


def test_excel_2_has_looks_by_number_and_later_records():
    """Version 2.1 has a table of looks. Cells name one of them, and a number above 62 stands in a record of its own."""
    records = [(0x0009, struct.pack("<HH", 2, 0x10))]
    records += [(0x001E, bytes([len(code)]) + code) for code in (b"General", b"0.00", b"m/d/yy")]
    # 64 looks: the first ones are General, 0.00 and a date, the last one is a date.
    kinds = [0, 1, 2, *[0] * 60, 2]
    records += [(0x0043, bytes([0, 0, kind, 0])) for kind in kinds]
    for r, (label, number, attributes) in enumerate([(b"a", 1.5, 1), (b"b", 45000, 2), (b"c", 45001, 63)], 1):
        records.append((0x0004, struct.pack("<HH", r, 0) + bytes([0, 0, 0, len(label)]) + label))
        if attributes == 63:
            records.append((0x0044, struct.pack("<H", 63)))
        records.append(
            (0x0003, struct.pack("<HH", r, 1) + bytes([attributes, 0, 0]) + struct.pack("<d", number))
        )
    records.append((0x0004, struct.pack("<HH", 0, 0) + bytes([0, 0, 0, 1]) + b"K"))
    records.append((0x0004, struct.pack("<HH", 0, 1) + bytes([0, 0, 0, 1]) + b"V"))
    # Some programs write the records of later versions among them.
    records += [
        (0x0204, struct.pack("<HHHH", 4, 0, 0, 1) + b"d"),
        (0x0203, struct.pack("<HHHd", 4, 1, 1, 7.25)),
    ]
    data = packed([*records, (EOF, b"")])
    with read(data) as found:
        assert values(found.sheets[0]) == [
            ("a", 1.5),
            ("b", dt.date(2023, 3, 15)),
            ("c", dt.date(2023, 3, 16)),
            ("d", 7.25),
        ]
    shown = doctwill.load_bytes("old.xls", data)
    assert shown.metadata["format"] == "xls" and not shown.warnings
    assert shown.content.split("\n")[4:] == [
        "| a | 1.50 |",
        "| b | 3/15/23 |",
        "| c | 3/16/23 |",
        "| d | 7.25 |",
    ]


def test_the_table_of_texts_may_say_less_or_come_in_pieces():
    """Some programs count no texts. Some leave a piece empty, or a byte behind the letters."""
    words = ["Part", "Bolt", "Screw driver"]
    table = b"".join(text(word) for word in words)
    lines = [(0x00FD, struct.pack("<HHHI", r, 0, 0, r)) for r in range(3)]
    lines += formula(1, 1, 2, whole(2))
    for count in (0, 1, 3):
        whole_table = [(0x00FC, struct.pack("<II", count, count) + table)]
        data = book(("Lager", 0, lines), tail=whole_table)
        with read(data) as found:
            assert [row[0] for row in values(found.sheets[0])] == ["Bolt", "Screw driver"]
            assert found.warnings == ()
        shown = doctwill.load_bytes("old.xls", data)
        assert not shown.warnings and all(word in shown.content for word in words)
    cut = len(table) - 2 * 6
    pieces = [table[:cut] + b"\0", b"", b"\1" + table[cut : cut + 4] + b"\0", b"\1" + table[cut + 4 :]]
    tail = [(0x00FC, struct.pack("<II", 3, 3) + pieces[0]), *[(0x003C, piece) for piece in pieces[1:]]]
    with read(book(("Lager", 0, lines), tail=tail)) as found:
        assert [row[0] for row in values(found.sheets[0])] == ["Bolt", "Screw driver"]
    # Fewer texts than the file says are a loss, and it is told.
    short = [(0x00FC, struct.pack("<II", 3, 3) + table[:-10])]
    with read(book(("Lager", 0, lines), tail=short)) as found:
        assert [row[0] for row in values(found.sheets[0])] == ["Bolt"]
        assert "The table of texts ends early. Some values may be missing." in found.warnings


def test_bits_that_are_no_number_show_an_error():
    lines = [cell(0, 0, "Sum"), cell(1, 0, float("nan")), cell(2, 0, float("inf")), cell(3, 0, 5)]
    data = book(("Lager", 0, lines))
    with read(data) as found:
        assert values(found.sheets[0]) == [
            (doctwill.CellError("#NUM!"),),
            (doctwill.CellError("#NUM!"),),
            (5,),
        ]
    shown = doctwill.load_bytes("old.xls", data)
    assert shown.content.split("\n")[2:] == ["| Sum |", "| --- |", "| #NUM! |", "| #NUM! |", "| 5 |"]


def test_a_sheet_that_the_file_only_names_is_missed():
    data = book(("Lager", 0, [*rows(STOCK), *formula(1, 3, 2, whole(2))]), ("Preise", 0, rows(STOCK)))
    place = data.index("Preise".encode("utf-16-le")) - 8
    assert data[place + 4 : place + 8] == b"\0\0\6\1"
    with read(data[:place] + b"\x77\x77\0\0" + data[place + 4 :]) as found:
        # Its records are there, and nothing says that they are those of this name.
        assert [sheet.name for sheet in found.sheets] == ["Lager", "Preise"]
    records = wages(closed=False)
    last = max(at for at, (kind, _) in enumerate(records) if kind == BOF)
    stream = packed(records[:last])
    with read(compound(stream)) as found:
        assert [sheet.name for sheet in found.sheets] == ["Löhne"]
        assert found.warnings == ("Sheets that the file names and does not hold: Orte.",)


def test_pictures_of_the_sheet_come_out():
    files = [png(40, 40), png(50, 30)]
    entries = b"".join(
        atom(0x62, 0xF007, bytes(36) + atom(0x6E00, 0xF01E, bytes(17) + file)) for file in files
    )
    lines = [*rows(STOCK), *formula(1, 3, 2, whole(2)), *shape(1), *shape(2, 3, 5)]
    hidden = (0x0208, struct.pack("<HHHHHHHH", 1, 0, 4, 255, 0, 0, 0x20, 15))
    for version in (0xF, 0):
        # Some programs forget to say in its head that a container is one.
        art = [(0x00EB, atom(version, 0xF000, atom(version, 0xF001, entries)))]
        with read(book(("Lager", 0, [*lines, hidden]), tail=art)) as found:
            pictures = found.sheets[0].images
            assert [(p.mime_type, p.read()) for p in pictures] == [("image/png", file) for file in files]
            assert [(p.from_cell, p.to_cell) for p in pictures] == [("G2", "J10"), ("G4", "J7")]


def stands(kind, first=1, last=8, flags=0x0616):
    """An object before Excel 97: its record says itself where it stands. 0x0100 hides it, 0x0200 shows it."""
    corners = struct.pack("<8H", 6, 0, first, 0, 9, 0, last + 1, 0)
    return (0x005D, struct.pack("<I3H", 1, kind, 1, flags) + corners + bytes(34))


def pictured(kind, data, system=1, **options):
    """One with a picture (2 a metafile, 9 a bitmap), which goes on in more records."""
    data = struct.pack("<HHI", kind, system, len(data)) + data
    first, *more = [data[at : at + 2000] for at in range(0, len(data), 2000)]
    return [stands(8, **options), (0x007F, first), *[(0x003C, part) for part in more]]


def bitmap(width, height):
    """A bitmap as it stands in a file, without the head of a file of its own."""
    line = bytes(3 * width) + bytes(-3 * width % 4)
    return struct.pack("<IHHHH", 12, width, height, 1, 24) + line * height


def metafile(*size):
    """A metafile that draws nothing, behind what the clipboard says of its size in hundredths of a millimeter."""
    drawing = struct.pack("<HHHIHIH", 1, 9, 0x0300, 12, 0, 3, 0) + struct.pack("<IH", 3, 0)
    return struct.pack("<4H", *(8, *size, 0) if size else (0, 0, 0, 0)) + drawing


def test_pictures_before_excel_97_stand_with_their_objects():
    lines = [
        *rows(STOCK, page="cp1252"),
        *pictured(9, bitmap(40, 30)),
        *pictured(2, metafile(2540, 1270), first=3, last=5),
        *pictured(2, metafile()),
        *pictured(9, bitmap(50, 20), flags=0x0716),
        *pictured(9, bitmap(60, 20), flags=0x0416),
        # One from a Macintosh is of another kind, and one that ends early is none.
        *pictured(2, metafile(), system=2),
        stands(8),
        (0x007F, struct.pack("<HHI", 9, 1, 5000) + bitmap(8, 8)),
    ]
    data = book(("Lager", 0, lines), ("Preise", 1, pictured(9, bitmap(70, 20))), early=True, page=1252)
    with read(data) as found:
        first, drawn, bare, *hidden = found.sheets[0].images
        head = struct.pack("<2sIHHI", b"BM", 26 + len(bitmap(40, 30)) - 12, 0, 0, 26)
        assert (first.mime_type, first.read()) == ("image/bmp", head + bitmap(40, 30))
        assert (first.from_cell, first.to_cell, first.hidden) == ("G2", "J10", False)
        assert (drawn.from_cell, drawn.to_cell) == ("G4", "J7")
        # One inch by half an inch, in twentieths of a point
        said = drawn.read()
        assert said[:4] == b"\xd7\xcd\xc6\x9a" and struct.unpack_from("<5H", said, 6) == (
            0,
            0,
            1440,
            720,
            1440,
        )
        assert said[22:] == bare.read() == metafile()[8:]
        assert drawn.mime_type == bare.mime_type == "image/wmf"
        assert [picture.hidden for picture in hidden] == [True, True]
    document = doctwill.load_bytes("old.xls", data, extract_images=True)
    found = [(one["source"]["sheet"], one["width"], one["height"]) for one in document.images]
    assert found == [("Lager", 40, 30)]
    assert document.metadata["hidden_content"]["pictures"] == 2


@pytest.mark.parametrize("version", [3, 4])
def test_a_file_of_one_sheet_shows_its_pictures(version):
    sheet = before_excel_5(version)
    data = sheet[:-4] + packed(pictured(9, bitmap(8, 6))) + sheet[-4:]
    with read(data) as found:
        (picture,) = found.sheets[0].images
        assert (picture.from_cell, picture.to_cell, picture.mime_type) == ("G2", "J10", "image/bmp")
    (image,) = doctwill.load_bytes("old.xls", data, extract_images=True).images
    assert (image["width"], image["height"]) == (8, 6)


def test_the_text_of_a_long_text_box_is_no_drawing():
    """Its record goes on in others, as a drawing does from Excel 97 on, whatever the bytes there look like."""
    # The beginning of a shape that waits for its text
    shape = struct.pack("<HHI", 0x000F, 0xF004, 24) + struct.pack("<HHIII", 0x0A02, 0xF00A, 8, 1, 0)
    boxes = [stands(6), (0x003C, shape), stands(6), (0x003C, b"All that a text box says " * 80)]
    data = book(
        ("Lager", 0, [*rows(STOCK, page="cp1252"), *boxes, *pictured(9, bitmap(40, 30))]),
        early=True,
        page=1252,
    )
    doc = doctwill.load_bytes("old.xls", data, extract_images=True)
    assert doc.warnings == [] and doc.metadata.get("hidden_content") is None
    assert [image["width"] for image in doc.images] == [40]


def test_a_chart_before_excel_97_stands_over_its_cells():
    chart = drawn(series("", (1, across(0, 1, 2, 2, 2))))
    lines = [*rows(STOCK, page="cp1252"), stands(5), *chart, stands(5, flags=0x0516), *chart]
    with read(book(("Lager", 0, lines), early=True, page=1252, tail=places(0))) as found:
        shown, hidden = found.sheets[0].charts
        assert (shown.from_cell, shown.to_cell, shown.hidden) == ("G2", "J10", False)
        assert hidden.hidden


def series(name, *sources, order=0, number=0, count=2):
    """A series of a chart: its name and the areas that its name (0), values (1) and categories (2) come from."""
    areas = []
    for kind, tokens in ((0, b""), *sources):
        head = struct.pack("<BBHHH", kind, 2 if tokens else 1, 0, 0, len(tokens))
        areas.append((0x1051, head + tokens))
        if not kind:
            areas.append((0x100D, b"\0\0" + text(name, "<B")))
    return [
        (0x1003, struct.pack("<6H", 3, 1, count, count, 1, 0)),
        (0x1033, b""),
        *areas,
        (0x1006, struct.pack("<4H", 0xFFFF, number, order, 0)),
        (0x1045, bytes(2)),
        (0x1034, b""),
    ]


def drawn(*lines, title=None, kept=(), visible=True):
    """A column chart with these series, and the values and categories that it keeps itself."""
    heading = [(0x1025, bytes(32)), (0x1033, b""), (0x100D, b"\0\0" + text(title or "", "<B"))]
    heading += [(0x1027, struct.pack("<3H", 1, 0, 0)), (0x1034, b"")]
    axes = [
        record
        for kind in (0, 1)
        for record in ((0x101D, struct.pack("<H16x", kind)), (0x1033, b""), (0x1034, b""))
    ]
    return [
        (BOF, struct.pack("<HHHHII", 0x0600, 0x0020, 0, 0, 0, 0)),
        (0x1002, bytes(16)),
        (0x1033, b""),
        *[record for one in lines for record in one],
        (0x1044, struct.pack("<HH", 2 if visible else 0, 0)),
        *(heading if title else []),
        (0x1041, bytes(18)),
        (0x1033, b""),
        *axes,
        (0x1014, bytes(20)),
        (0x1033, b""),
        (0x1017, struct.pack("<3H", 0, 150, 0)),
        (0x1034, b""),
        (0x1034, b""),
        (0x1034, b""),
        *kept,
        (EOF, b""),
    ]


def placed(records, top=1, bottom=8):
    """A chart over some rows of a sheet."""
    (art, body), (_, box) = shape(7, top, bottom)
    return [(art, body), (0x005D, box[:4] + b"\5\0" + box[6:]), *records]


def charts(sheet):
    return [
        (chart.type, chart.title, [(s.name, s.categories, s.values) for s in chart.series])
        for chart in sheet.charts
    ]


def test_a_chart_has_the_values_that_the_file_keeps():
    """Of a chart without cells the file has only what the chart keeps. Its series have an order of their own."""
    kept = []
    for kind, columns in ((2, [["North", "South"]] * 2), (1, [[7, 8.5], [5, 6]])):
        kept.append((0x1065, struct.pack("<H", kind)))
        kept += [cell(r, c, value) for c, column in enumerate(columns) for r, value in enumerate(column)]
    lines = [series("2025", (1, b""), (2, b""), order=1), series("2024", (1, b""), (2, b""), number=1)]
    chart = drawn(*lines, title="People by town", kept=kept)
    towns = ("North", "South")
    found = [("bar", "People by town", [("2024", towns, (5, 6)), ("2025", towns, (7, 8.5))])]
    with read(book(("Lager", 0, [*rows(STOCK), *placed(chart)]))) as opened:
        (sheet,) = opened.sheets
        assert charts(sheet) == found
        assert (sheet.charts[0].from_cell, sheet.charts[0].to_cell) == ("G2", "J10")


@pytest.mark.parametrize("visible", [True, False])
def test_a_chart_has_the_values_of_its_cells(visible):
    """Excel redraws a chart from its cells, without the rows that are hidden when it is told so. A category that
    is a date reads as the sheet shows it."""
    lines = [
        *rows([["Day", "Bolt", "Nut"]]),
        *[
            record
            for r in range(1, 5)
            for record in (cell(r, 0, 45000 + r, DAY), cell(r, 1, r), cell(r, 2, r * 10))
        ],
        cell(3, 0, "later"),
        (0x0208, struct.pack("<HHHHHHHH", 2, 0, 3, 255, 0, 0, 0x20, 15)),
        *formula(5, 1, 10, area(1, 4, 1, 1), SUM),
    ]
    days = (2, across(0, 1, 4, 0, 0))
    chart = drawn(
        series("Bolt", (1, across(0, 1, 4, 1, 1)), days, count=4),
        series("Nut", (1, across(0, 1, 4, 2, 2)), days, count=4, order=1, number=1),
        visible=visible,
    )
    labels = ("2023-03-16", "2023-03-17", "later", "2023-03-19")
    with read(book(("Lager", 0, [*lines, *placed(chart)]), tail=places(0))) as found:
        ((kind, title, lists),) = charts(found.sheets[0])
        assert (kind, title) == ("bar", None)
        for name, categories, amounts in lists:
            wanted = [r * (10 if name == "Nut" else 1) for r in range(1, 5)]
            seen = [
                (label, amount)
                for label, amount in zip(categories, amounts, strict=True)
                if amount is not None
            ]
            every = list(zip(labels, wanted, strict=True))
            assert seen == ([every[0], *every[2:]] if visible else every)


def test_categories_of_a_chart_stand_in_groups():
    lines = rows([["Year", "Half", "Sold"], ["2024", "first", 3], [None, "second", 4], ["2025", "first", 5]])
    lines += formula(4, 2, 12, area(1, 3, 2, 2), SUM)
    chart = drawn(series("Sold", (1, across(0, 1, 3, 2, 2)), (2, across(0, 1, 3, 0, 1)), count=3))
    with read(book(("Lager", 0, lines), ("Bild", 0, chart), tail=places(0))) as found:
        sheet = found.sheets[1]
        assert sheet.kind == "chartsheet"
        ((one,),) = [chart.series for chart in sheet.charts]
        assert one.values == (3, 4, 5)
        assert one.category_levels == (
            ((0, "first"), (1, "second"), (2, "first")),
            ((0, "2024"), (2, "2025")),
        )


def test_a_heading_centred_over_columns_names_them_all():
    """A text that is centred across the empty cells behind it stands over their columns, as a merged cell does."""
    lines = [
        cell(0, 1, "Store", OVER),
        *[(0x0201, struct.pack("<HHH", 0, c, OVER)) for c in (2, 3, 4)],
        cell(1, 1, "Bolts", OVER),
        (0x0201, struct.pack("<HHH", 1, 2, OVER)),
        cell(1, 3, "Nuts", OVER),
        (0x0201, struct.pack("<HHH", 1, 4, OVER)),
        *rows([["Month", "In", "Out", "In", "Out"], ["May", 4, 3, 2, 1], ["June", 5, 6, 7, 8]], first=2),
        *formula(5, 1, 9, area(3, 4, 1, 1), SUM),
    ]
    with read(book(("Lager", 0, lines))) as found:
        (sheet,) = found.sheets
        (table,) = sheet.tables
        assert [title.text for title in table.title_rows] == ["Store"]
        names = [column.name for column in table.columns]
        assert names == ["Month", "Bolts/In", "Bolts/Out", "Nuts/In", "Nuts/Out"]
        assert values(sheet)[0] == ("May", 4, 3, 2, 1) and sheet.merges == ()


def test_a_sheet_of_full_height():
    lines = rows([["Item", "Count", "Sum"]])
    lines += [record for r in range(1, 65536) for record in (cell(r, 0, "x"), cell(r, 1, r))]
    lines += formula(65535, 2, 2147450880, area(1, 65535, 1, 1), SUM)
    with read(book(("Lang", 0, lines))) as found:
        (table,) = found.sheets[0].tables
        assert table.range == "A1:C65536"
        *_, last = table.iter_rows()
        assert last.number == 65536 and last.values == ("x", 65535, 2147450880)
        assert found.sheets[0].formulas == {"C65536": "=SUM(B2:B65536)"}


@pytest.mark.parametrize(
    ("limit", "size"),
    [
        ("max_sheets", 1),
        ("max_cells", 5),
        ("max_rows", 1),
        ("max_columns", 2),
        ("max_value_bytes", 3),
        ("max_total_bytes", 3000),
        ("max_annotations", 1),
    ],
)
def test_limits_hold_and_have_their_names(limit, size):
    lines = [*rows(STOCK), *formula(1, 3, 2, whole(2)), *formula(2, 3, 2, whole(2))]
    data = book(("Lager", 0, lines), ("Preise", 0, rows(STOCK)))
    limits = doctwill.WorkbookLimits(**{limit: size})
    with pytest.raises(doctwill.WorkbookLimitError) as stop, read(data, limits=limits) as found:
        [values(sheet) for sheet in found.sheets]
    assert stop.value.limit == limit


CHART = (BOF, struct.pack("<HHHHII", 0x0600, 0x0020, 0, 0, 0, 0))


def many_axes():
    group = [(0x1014, bytes(20)), (0x1033, b""), (0x1018, bytes(2)), (0x1034, b"")]
    return [
        (
            "Bild",
            0,
            [CHART, (0x1041, bytes(18)), *[(0x101D, b"\1" + bytes(17))] * 2000, *group * 2000, (EOF, b"")],
        )
    ]


def many_series():
    return [("Bild", 0, [CHART, *[(0x1003, bytes(12))] * 100_000, (EOF, b"")])]


def long_categories():
    """Categories that all have the same text of 60,000 letters."""
    lines = [(0x00FD, struct.pack("<HHHI", r, 0, 0, 0)) for r in range(4000)]
    return [("Lager", 0, lines), ("Bild", 0, drawn(series("", (2, across(0, 0, 3999, 0, 0)), count=4000)))]


def long_formulas():
    """Cells that share a formula with a name of 250 letters in it, sixty times."""
    name = b"\x43" + struct.pack("<HH", 1, 0)
    tokens, own = name + (name + JOIN) * 59, b"\x01" + struct.pack("<HH", 0, 0)
    head = struct.pack("<HHBBBBH", 0, 3999, 0, 0, 0, 3, len(tokens))
    lines = [record for r in range(4000) for record in formula(r, 0, r, own)]
    return [("Lager", 0, [lines[0], (0x04BC, head + tokens), *lines[1:]])]


def far_links():
    """Links to a file 65,535 folders further up."""
    path = b"a.xls\0"
    body = bytes.fromhex(
        "d0c9ea79f9bace118c8200aa004ba90b0200000001000000" + "0303000000000000c000000000000046"
    )
    body += struct.pack("<HI", 0xFFFF, len(path)) + path + bytes(28)
    links = [(0x01B8, struct.pack("<4H", r, r, 0, 0) + body) for r in range(1000)]
    return [("Lager", 0, [*rows(STOCK), *links])]


def hidden_rows():
    """Sheets whose rows are hidden unless they say otherwise, with a cell in the last one."""
    lines = [(0x0225, struct.pack("<HH", 2, 0)), cell(0, 0, "a"), cell(65535, 0, "z")]
    return [(f"Lager {n}", 0, lines) for n in range(40)]


def many_pictures():
    """A shape that names a picture a thousand times and has a long description."""
    words = ("d" * 30000 + "\0").encode("utf-16-le")
    table = struct.pack("<HI", 0xC381, len(words)) + struct.pack("<HI", 0x4104, 1) * 1000 + words
    body = atom(0x4B2, 0xF00A, struct.pack("<II", 1025, 0xA00)) + atom(1001 << 4 | 3, 0xF00B, table)
    body += atom(0, 0xF010, struct.pack("<9H", 2, 6, 0, 1, 0, 9, 0, 8, 0)) + atom(0, 0xF011, b"")
    art = atom(0xF, 0xF004, body)
    pieces = [(0x00EC if at == 0 else 0x003C, art[at : at + 8000]) for at in range(0, len(art), 8000)]
    return [("Lager", 0, [*rows(STOCK), *pieces, (0x005D, struct.pack("<5H16x", 0x15, 0x12, 8, 1, 0))])]


@pytest.mark.parametrize(
    ("make", "size", "told"),
    [
        (many_axes, 20_000, False),
        (many_series, 400_000, False),
        (long_categories, 8_500_000, True),
        (long_formulas, 9_000_000, True),
        (far_links, 150_000, False),
        (hidden_rows, 100_000, False),
        (many_pictures, 250_000, False),
    ],
)
def test_a_small_file_does_not_fill_the_memory(make, size, told):
    """What a few bytes can repeat ends at a fixed count or at a part of `max_total_bytes`, and then it is told."""
    name = "n" * 250
    more = [(0x0018, struct.pack("<HBBHHHBBBB", 0, 0, len(name), *[0] * 7) + b"\0" + name.encode())]
    word = text("x" * 60000)
    pieces = [word[at : at + 8000] for at in range(3, len(word), 8000)]
    more += [(0x00FC, struct.pack("<II", 1, 1) + word[:3]), *[(0x003C, b"\1" + piece) for piece in pieces]]
    blip = atom(0x62, 0xF007, bytes(36) + atom(0x6E00, 0xF01E, bytes(17) + png(40, 40)))
    more.append((0x00EB, atom(0xF, 0xF000, atom(0xF, 0xF001, blip))))
    data = book(*make(), more=places(0), tail=more)
    most = 1 << 26
    package, warnings = doctwill._native.xls_package(data, [256, 10_000_000, 100_000, 100_000, most], True)
    # The texts that cells share take 60,000 letters of it.
    assert len(package) < size + 70_000
    said = "Some formulas or values of charts are left out: the file repeats more than "
    assert [said + f"max_total_bytes={most} allows."] == warnings if told else not warnings
    with read(data, limits=doctwill.WorkbookLimits(max_total_bytes=most)) as found:
        assert found.sheets and found.incomplete is told
        for sheet in found.sheets:
            assert all(len(chart.series) <= 255 for chart in sheet.charts)


def test_a_damaged_workbook_gives_what_is_left():
    records = wages()
    at = next(n for n, (kind, data) in enumerate(records) if kind == 0x00FD and data[:4] == b"\3\0\0\0")
    records[at] = (records[at][0], records[at][1][:7])
    with read(workbook(records)) as found:
        assert found.warnings == ("A cell record on sheet Löhne is cut short. Some values may be missing.",)
        people = [row[0] for row in values(found.sheets[0])]
        assert "Person 5" in people and "Person 3" not in people
    with pytest.raises(doctwill.InvalidWorkbookError):
        read(workbook(wages())[:700])
    with pytest.raises(doctwill.InvalidWorkbookError):
        read(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + bytes(3000))


def calculations():
    measures = [
        *rows([[5, 7], [12, 15]]),
        *formula(0, 2, 12, ref(0, 0), ref(0, 1), ADD),
        *formula(1, 2, 17, area(0, 1, 0, 0), SUM),
        *formula(2, 2, 135, elsewhere(0, 0, 0)),
    ]
    return book(("Loads", 0, measures), ("Rates", 0, rows([[135]])), more=places(1))


def test_visible_xls_formulas_are_the_same_in_the_document_and_typed_reader(tmp_path):
    path = tmp_path / "measure.xls"
    path.write_bytes(calculations())
    with read(path.read_bytes()) as wb:
        expected = dict(wb.sheets[0].formulas)
    assert expected == {"C1": "=A1+B1", "C2": "=SUM(A1:A2)", "C3": "=Rates!A1"}
    plain = doctwill.load(path)
    assert "formulas" not in plain.metadata
    doc = doctwill.load(path, include_formulas=True)
    assert doc.content == plain.content
    formulas = doc.metadata["formulas"]
    assert [(r["sheet"], r["cell"], r["formula"], r["cached"]) for r in formulas] == [
        ("Loads", "C1", expected["C1"], "12"),
        ("Loads", "C2", expected["C2"], "17"),
        ("Loads", "C3", expected["C3"], "135"),
    ]
    assert json.loads(doctwill.convert(path, to="json"))["metadata"]["formulas"] == formulas
    xml = doctwill.convert(path, to="xml")
    for addr, expr in expected.items():
        assert f'address="{addr}" formula="{expr}"' in xml


def test_xls_formula_passages_name_the_cell_expression_and_stored_result(tmp_path):
    path = tmp_path / "measure.xls"
    path.write_bytes(calculations())
    (item,) = doctwill.ingest(path)
    packets = [p for p in item.chunks if p["kind"] == "formula"]
    assert packets
    assert all(p["program"]["executed"] is False for p in packets)
    text = "\n".join(p["text"] for p in packets)
    for address, expression in [("C1", "A1+B1"), ("C2", "SUM(A1:A2)"), ("C3", "Rates!A1")]:
        assert address in text and expression in text
    assert "sum" in text.lower() and "A1 + B1" in text
    ids = {e["id"] for c in item.chunks if c["kind"] == "table" for e in c["evidence"]}
    assert ids.isdisjoint(e["id"] for c in packets for e in c["evidence"])
    assert {f["cell"]: f["cached"] for c in packets for f in c["program"]["formulas"]} == {
        "C1": "12",
        "C2": "17",
        "C3": "135",
    }
    converted = doctwill.convert(path, to="chunks")
    assert [c["text"] for c in converted] == [p["text"] for p in item.chunks]
    assert any("SUM(A1:A2)" in c["text"] for c in converted)


def test_xls_hidden_cells_do_not_give_formulas_to_the_inventory_or_passages(tmp_path):
    hidden_row = (0x0208, struct.pack("<8H", 2, 0, 4, 255, 0, 0, 0x20, 15))
    hidden_column = (0x007D, struct.pack("<6H", 3, 3, 2304, 0, 1, 0))
    visible = [
        *rows([["Name", "Rate"], ["Cable", 30]]),
        *formula(1, 2, 45, whole(45)),
        *formula(1, 3, 7061, whole(7061)),
        *formula(2, 2, 7062, whole(7062)),
        *formula(3, 2, 7063, whole(7063), look=SILENT),
        hidden_row,
        hidden_column,
    ]
    data = book(("Open", 0, visible), ("Closed", 1, formula(0, 0, 7064, whole(7064))))
    path = tmp_path / "visible.xls"
    path.write_bytes(data)
    doc = doctwill.load(path, include_formulas=True)
    assert [cell["formula"] for cell in doc.metadata["formulas"]] == ["=45"]
    with pytest.warns(doctwill.DocumentWarning, match="formula in 1 cell"):
        doctwill.load(path)
    assert not any(str(n) in doctwill.convert(path, to="explain") for n in range(7061, 7065))
    (item,) = doctwill.ingest(path)
    assert not any(f"={n}" in repr(item.chunks) for n in range(7061, 7065))


def test_a_hidden_xls_formula_keeps_only_its_result_on_a_protected_sheet(tmp_path):
    secret = (XF, struct.pack("<HHHB", 0, 164, 2, 0) + bytes(13))
    protect = (0x0012, struct.pack("<H", 1))
    rows1 = [
        *rows([["Item", "Total"], ["Cable", None]]),
        *formula(1, 1, 83, whole(81), whole(2), ADD, look=len(CODES)),
    ]
    path = tmp_path / "secret.xls"
    path.write_bytes(book(("Data", 0, [protect, *rows1]), tail=[secret]))
    doc = doctwill.load(path, include_formulas=True)
    assert "83" in doc.content and doc.metadata.get("formulas") == []
    assert doc.metadata["hidden_content"]["formulas"] == 1
    (item,) = doctwill.ingest(path)
    assert not any(c["kind"] == "formula" for c in item.chunks)
    assert "=81+2" not in repr(item.chunks)
    assert not doctwill.Loader().load(path)._program_notice("markdown")
    assert "=81+2" not in doctwill.convert(path, to="explain")
    # The same style without sheet protection leaves the expression visible.
    path.write_bytes(book(("Data", 0, rows1), tail=[secret]))
    assert doctwill.load(path, include_formulas=True).metadata["formulas"][0]["formula"] == "=81+2"


def test_xls_reports_a_formula_it_cannot_decode_and_keeps_the_others(tmp_path):
    entries = [
        *rows([["Value", "Price"], [9, None]]),
        *formula(1, 1, 18, ref(1, 0), whole(2), TIMES),
        *formula(2, 1, 87, b"\xff"),
    ]
    path = tmp_path / "odd.xls"
    path.write_bytes(book(("Info", 0, entries)))
    doc = doctwill.load(path, include_formulas=True)
    assert [x["formula"] for x in doc.metadata["formulas"]] == ["=A2*2"]
    assert any("1 XLS formula" in w for w in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and any("1 XLS formula" in w for w in item.warnings)
    assert any("=A2*2" in c["text"] for c in item.chunks)
    assert not any("XLS formula" in w for w in doctwill.load(path).warnings)


def test_shared_xls_formulas_keep_their_own_addresses_and_calculation_group(tmp_path):
    token = near(0, -2) + near(0, -1) + TIMES
    ref = b"\x01" + struct.pack("<HH", 1, 2)
    body = [*rows([["Rate", "Hours", "Total"], [10, 4], [20, 3], [30, 1]]), *formula(1, 2, 40, ref)]
    body.append((0x04BC, struct.pack("<HHBBBBH", 1, 3, 2, 2, 0, 3, len(token)) + token))
    body += formula(2, 2, 60, ref) + formula(3, 2, 30, ref)
    path = tmp_path / "shared.xls"
    path.write_bytes(book(("Orders", 0, body)))
    doc = doctwill.load(path, include_formulas=True)
    assert [e["formula"] for e in doc.metadata["formulas"]] == ["=A2*B2", "=A3*B3", "=A4*B4"]
    (item,) = doctwill.ingest(path)
    groups = [f for c in item.chunks if c["kind"] == "formula" for f in c["program"]["formulas"]]
    assert len(groups) == 1 and groups[0]["range"] == "C2:C4"


@pytest.mark.parametrize("values", [True, False])
def test_legacy_formulas_without_a_stored_result_are_not_silent(tmp_path, values):
    writer = pytest.importorskip("xlwt")
    path = tmp_path / "lazy.xls"
    workbook = writer.Workbook()
    sheet = workbook.add_sheet("Measure")
    rates = workbook.add_sheet("Rates")
    if values:
        sheet.write(0, 0, 17)
        sheet.write(0, 1, 11)
        rates.write(0, 0, 84)
    for n, expression in enumerate(["A1+B1", "SUM(A1:B1)", "Rates!A1"]):
        sheet.write(n, 2, writer.Formula(expression))
    workbook.save(str(path))
    doc = doctwill.load(path, include_formulas=True)
    formulas = doc.metadata["formulas"]
    assert [(d["cell"], d["formula"], d["cached"]) for d in formulas] == [
        ("C1", "=A1+B1", None),
        ("C2", "=SUM(A1:B1)", None),
        ("C3", "=Rates!A1", None),
    ]
    assert any("3 formulas have no stored result" in message for message in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial"
    text = "\n".join(c["text"] for c in item.chunks if c["kind"] == "formula")
    assert all(d["formula"] in text for d in formulas)
    assert "→ 28" not in text
    with pytest.warns(doctwill.IncompleteWarning):
        xml = doctwill.convert(path, to="xml")
    for entry in formulas:
        assert xml.count(f'address="{entry["cell"]}" formula="{entry["formula"]}"') == 1
    native, _ = doctwill.Loader(include_formulas=True)._noted(path.name, path.read_bytes(), passages=True)
    assert native.metadata == {k: v for k, v in doc.metadata.items() if k != "formulas"}


def test_xls_formula_citations_keep_tab_order_and_respect_small_budgets(tmp_path):
    from doctwill._native import count_tokens

    path = tmp_path / "parts.xls"
    body = [*rows([[5, 7]]), *formula(0, 2, 12, ref(0, 0), ref(0, 1), ADD)]
    path.write_bytes(book(("West", 0, body), ("East", 0, body)))
    for budget in (16, 96, 4096):
        (item,) = doctwill.ingest(path, chunk_size=budget)
        packets = [p for p in item.chunks if p["kind"] == "formula"]
        assert list(dict.fromkeys(e["sheet"] for p in packets for e in p["evidence"])) == ["West", "East"]
        assert all(count_tokens(p["text"]) <= budget for p in packets)
        assert all(count_tokens(u["text"]) <= min(384, budget) for p in packets for u in p.units)
    (from_bytes,) = doctwill.ingest(path.read_bytes())
    assert [c["text"] for c in from_bytes.chunks] == [c["text"] for c in item.chunks]


def test_a_broken_formula_cannot_become_the_preceding_cells_formula(tmp_path):
    path = tmp_path / "truncated.xls"
    lines = [*rows([["First", 14]]), *formula(1, 2, 1, whole(1))]
    # A formula with an impossible column number follows an ordinary visible cell.
    lines += formula(2, 999, 72, whole(75), whole(3), b"\x04")
    path.write_bytes(book(("Visible", 0, lines)))
    formulas = doctwill.load(path, include_formulas=True).metadata.get("formulas", [])
    assert [(f["cell"], f["formula"]) for f in formulas] == [("C2", "=1")]


def test_a_short_formula_preview_keeps_its_own_limit_when_the_table_has_the_full_value(tmp_path):
    name = ("Account " + "description " * 15).strip()
    entries = [*rows([["Account", "Label"], [name, None]]), *formula(1, 1, name, ref(1, 0))]
    path = tmp_path / "report.xls"
    path.write_bytes(book(("Ledger", 0, entries)))
    (item,) = doctwill.ingest(path)
    assert item.status == "ok" and not item.warnings
    assert any(name in c["text"] for c in item.chunks if c["kind"] == "table")
    (entry,) = [c for c in item.chunks if c["kind"] == "formula"]
    assert entry["program"]["partial"]
    assert any("abbreviated" in message for message in entry["limitations"])


def test_xls_says_how_many_expressions_did_not_fit_the_inventory(tmp_path):
    path = tmp_path / "limited.xls"
    records = rows([["Item", "First"], ["Parts", 1]])
    for n in range(2, 22):
        records.extend(formula(1, n, n, whole(n)))
    path.write_bytes(book(("Visible", 0, records)))
    doc = doctwill.load(path, include_formulas=True, max_blocks=8)
    assert len(doc.metadata["formulas"]) == 8
    assert doc.metadata["incomplete"] and any("12 XLS formulas" in w for w in doc.warnings)
    (item,) = doctwill.ingest(path, limits={"max_blocks": 8})
    assert item.status == "partial" and any("12 XLS formulas" in w for w in item.warnings)


@pytest.mark.parametrize("stored", ["123456789012345678901", "17.250", "1.0E10", "00125"])
def test_a_numeric_looking_string_stays_exact_in_xls_formula_evidence(tmp_path, stored):
    path = tmp_path / "identifiers.xls"
    cells = [*rows([["Identifier", "Copy"], [stored, None]]), *formula(1, 1, stored, ref(1, 0))]
    path.write_bytes(book(("Codes", 0, cells)))
    (item,) = doctwill.ingest(path)
    (entry,) = [f for c in item.chunks if c["kind"] == "formula" for f in c["program"]["formulas"]]
    assert entry["cached"] == stored and entry["inputs"][0]["value"] == stored


def test_the_xls_formula_descriptions_use_the_callers_byte_limit(tmp_path):
    path = tmp_path / "limits.xls"
    cells = rows([["Part", "Value"], ["Batch", 1]])
    for n in range(2, 34):
        cells.extend(formula(1, n, n, whole(n)))
    path.write_bytes(book(("Schedule", 0, cells)))
    limits = {"max_output_bytes": 1024}
    # The expressions and their results fit. The descriptions and their evidence do not.
    assert len(doctwill.load(path, include_formulas=True, **limits).metadata["formulas"]) == 32

    def count(packets):
        return sum(len(packet["program"]["formulas"]) for packet in packets if packet["kind"] == "formula")

    (full,) = doctwill.ingest(path)
    assert count(full.chunks) == 32 and full.status == "ok"
    (small,) = doctwill.ingest(path, limits=limits)
    kept = count(small.chunks)
    assert 0 < kept < 32 and small.status == "partial"
    message = f"{32 - kept} XLS formula groups"
    assert any(message in warning and "max_output_bytes" in warning for warning in small.warnings)
    with pytest.warns(doctwill.DocumentWarning, match=message):
        converted = doctwill.convert(path, to="chunks", limits=limits)
    assert count([part["packet"] for part in converted]) == kept
    pair = list(doctwill.ingest([path, path.read_bytes()], limits=limits, workers=2))
    assert len(pair) == 2
    for item in pair:
        assert (
            item.status == "partial"
            and any(message in w for w in item.warnings)
            and count(item.chunks) == kept
        )
    both = list(doctwill.convert_all([path, path.read_bytes()], to="chunks", limits=limits, workers=2))
    assert len(both) == 2
    assert all(item.status == "partial" and any(message in w for w in item.warnings) for item in both)


@pytest.mark.parametrize("ending", ["xls", "XLS", "xlt", "xla", "bin"])
def test_formula_passages_follow_the_workbook_format_with_another_extension(tmp_path, ending):
    path = tmp_path / ("original." + ending)
    path.write_bytes(calculations())
    (item,) = doctwill.ingest(path)
    assert item.format == "xls"
    assert {
        f["expression"] for c in item.chunks if c["kind"] == "formula" for f in c["program"]["formulas"]
    } == {"=A1+B1", "=SUM(A1:A2)", "=Rates!A1"}


def test_the_direct_inventory_and_the_listed_inventory_describe_the_same_cells():
    # An invisible mark in a sheet name occurs once in each entry of the list.
    name = "Distri\u206abution"
    rows_ = rows([["Item", "Copies"], ["Notices", 3]])
    for r in range(1, 10):
        rows_.extend(formula(r, 2, "Ord\u206aer", b"\x17" + text("Ord\u206aer", "<B")))
    data = book((name, 0, rows_))
    loader = doctwill.Loader(include_formulas=True, include_table_cells=True, include_workflows=True)
    direct, _ = loader._noted("forms.xls", data, passages=True)
    listed, _ = loader._noted("forms.xls", data)
    assert len(listed.metadata["formulas"]) == 9
    assert direct.metadata["hidden_content"]["characters"] >= 27
    assert direct.metadata == {k: v for k, v in listed.metadata.items() if k != "formulas"}
    assert direct._xls_formulas(512, 3) == listed._xls_formulas(512, 3)
    assert direct.warnings == listed.warnings
    assert "\u206a" not in json.dumps(direct._xls_formulas(512, 3), ensure_ascii=False)


def test_the_default_xls_note_counts_only_visible_expressions(tmp_path):
    path = tmp_path / "sums.xls"
    path.write_bytes(calculations())
    with pytest.warns(doctwill.DocumentWarning, match="3 cells.*--explain") as notices:
        plain = doctwill.load(path)
    assert len(notices) == 1
    assert not plain.warnings and "formulas" not in plain.metadata
    with pytest.warns(doctwill.DocumentWarning, match="3 cells"):
        assert doctwill.convert(path) == plain.content
    text = doctwill.convert(path, to="explain")
    assert all(s in text for s in ("C1: =A1+B1", "C2: =SUM(A1:A2)", "C3: =Rates!A1"))
    packed = doctwill.convert(path, to="chunks")
    assert all(c["text"] in text for c in packed if c["packet"]["kind"] == "formula")
    assert len(text.encode()) <= 1.3 * sum(len(c["text"].encode()) for c in packed)
    (item,) = doctwill.convert_all([path])
    assert item.status == "ok" and len(item.warnings) == 1 and "3 cells" in item.warnings[0]


def test_the_xls_notice_counts_an_array_once_and_shared_writes_separately(tmp_path):
    # Three cells share a relative expression. Three more hold results of one array.
    path = tmp_path / "array.xls"
    entries = rows([["Unit", "Count", "Price", "Total", "Twice"], ["A", 1, 4], ["B", 2, 5], ["C", 3, 2]])
    shared = near(0, -2) + near(0, -1) + TIMES
    anchor = b"\x01" + struct.pack("<HH", 1, 3)
    entries += formula(1, 3, 4, anchor)
    entries.append((0x04BC, struct.pack("<HHBBBBH", 1, 3, 3, 3, 0, 3, len(shared)) + shared))
    entries += formula(2, 3, 10, anchor) + formula(3, 3, 6, anchor)
    twice = area(1, 3, 3, 3) + whole(2) + TIMES
    for row, value in enumerate([8, 20, 12], 1):
        entries += formula(row, 4, value, b"\x01" + struct.pack("<HH", 1, 4))
        if row == 1:
            entries.append((0x0221, struct.pack("<HHBBHIH", 1, 3, 4, 4, 0, 0, len(twice)) + twice))
    path.write_bytes(book(("Items", 0, entries)))
    full = doctwill.load(path, include_formulas=True)
    assert {f["cell"] for f in full.metadata["formulas"]} == {"D2", "D3", "D4", "E2"}
    with pytest.warns(doctwill.DocumentWarning, match="formulas in 4 cells"):
        default = doctwill.load(path)
    assert full.content == default.content
