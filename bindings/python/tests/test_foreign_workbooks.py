"""Files of other spreadsheet programs: SYLK, DIF and the XML of Gnumeric. Each reader takes them, by what they hold."""

import datetime as dt
import gzip
import subprocess
import time

import doctwill
import pytest
from doctwill import read_workbook
from doctwill.workbook.model import CellError, InvalidWorkbookError, WorkbookLimitError, WorkbookLimits


@pytest.fixture(autouse=True)
def alone(monkeypatch):
    monkeypatch.setattr(subprocess, "Popen", lambda *_, **__: pytest.fail("another program was started"))


def read(data, name, **options):
    return read_workbook(data.encode() if isinstance(data, str) else data, filename=name, **options)


def rows(sheet):
    (table,) = sheet.tables
    return [tuple(column.name for column in table.columns), *(row.values for row in table.iter_rows())]


def uncached(book):
    """The formulas of the first table that have no result."""
    return [(one.cell, one.formula) for one in book.sheets[0].tables[0].uncached_formulas]


def only(data, name, **options):
    with read(data, name, **options) as book:
        (sheet,) = book.sheets
        return rows(sheet)


def load(tmp_path, data, name):
    path = tmp_path / name
    path.write_bytes(data.encode() if isinstance(data, str) else data)
    return doctwill.load(path)


def passages(tmp_path, data, name):
    path = tmp_path / name
    path.write_bytes(data.encode() if isinstance(data, str) else data)
    (document,) = doctwill.ingest(path)
    return document, " ".join(str(chunk["text"]) for chunk in document.chunks)


# --------------------------------------------------------------------------- SYLK


def sylk(*records, head=("ID;PWXL;N;E",), end="\r\n"):
    return end.join([*head, *records, "E", ""])


PICTURES = ("P;PGeneral", "P;P0.00", "P;Pyyyy\\-mm\\-dd", 'P;P"$"#,##0.00;;[Red]\\-"$"#,##0.00')
STOCK = sylk(
    *PICTURES,
    "P;FArial;M200",
    "F;P0;DG0G8;M255",
    "B;Y3;X5;D0 0 2 4",
    "O;L;D;V0;K47;G100 0.001",
    'F;SDM5;Y1;X1\r\nC;K"Part"',
    'F;SDM5;X2\r\nC;K"Count"',
    'F;SDM5;X3\r\nC;K"Price"',
    'F;SDM5;X4\r\nC;K"Since"',
    'F;SDM5;X5\r\nC;K"Ready"',
    'C;Y2;X1;K"Nut;; M5"',
    "C;X2;K3",
    "F;P3;FC2G;X3\r\nC;K1234.5",
    "F;P2;FG0G;X4\r\nC;K44259",
    "C;X5;KTRUE",
    'C;Y3;X1;K"5" pipe"',
    "C;X2;K4",
    "F;P3;FC2G;X3\r\nC;K2",
    "F;P2;FG0G;X4\r\nC;K44260",
    "C;X5;K#N/A",
)


def test_a_sylk_sheet_has_its_values(tmp_path):
    found = only(STOCK, "stock.slk")
    assert found[:2] == [
        ("Part", "Count", "Price", "Since", "Ready"),
        ("Nut; M5", 3, 1234.5, dt.date(2021, 3, 4), True),
    ]
    assert found[2][:4] == ('5" pipe', 4, 2, dt.date(2021, 3, 5))
    assert found[2][4] == CellError("#N/A")
    with read(STOCK, "stock.slk") as book:
        assert (book.format, book.sheets[0].name) == ("slk", "stock")
    document = load(tmp_path, STOCK, "stock.slk")
    assert document.metadata["format"] == "slk"
    assert "| Nut; M5 | 3 | $1,234.50 | 2021-03-04 | TRUE |" in document.content
    ingested, text = passages(tmp_path, STOCK, "stock.slk")
    assert (ingested.format, ingested.status) == ("slk", "ok")
    assert "Nut; M5" in text and "2021-03-05" in text


def test_a_cell_without_a_format_has_that_of_its_column():
    data = sylk(
        *PICTURES,
        "F;P2;FG0G;C2",
        "F;FF1G;C3",
        'C;Y1;X1;K"Name"',
        'C;X2;K"Day"',
        'C;X3;K"Size"',
        'C;Y2;X1;K"a"',
        "F;SM0;X2\r\nC;K44259",
        "C;X3;K2.25",
        'C;Y3;X1;K"b"',
        "F;P1;FF2G;X2\r\nC;K44259",
        "C;X3;K3",
    )
    with read(data, "a.slk") as book:
        (table,) = book.sheets[0].tables
        found = [row.values for row in table.iter_rows()]
        assert found == [("a", dt.date(2021, 3, 4), 2.25), ("b", 44259, 3)]
        assert table.columns[2].number_format == "0.0"


def test_what_a_sylk_sheet_hides_is_told_as_hidden(tmp_path):
    data = sylk(
        "F;W2 2 0",
        "F;W1 1 12",
        'C;Y1;X1;K"Name"\r\nC;X2;K"Secret"\r\nC;X3;K"Count"',
        'C;Y2;X1;K"a"\r\nC;X2;K"hush"\r\nC;X3;K1',
        "F;M0;R3",
        'C;Y3;X1;K"unseen"\r\nC;X2;K"x"\r\nC;X3;K2',
        'C;Y4;X1;K"c"\r\nC;X2;K"y"\r\nC;X3;K3',
    )
    with read(data, "a.slk") as book:
        (sheet,) = book.sheets
        assert (sheet.hidden_rows, sheet.hidden_columns) == ((3,), ("B",))
    text = load(tmp_path, data, "a.slk").content
    assert "| a | 1 |" in text and "hush" not in text and "unseen" not in text


def test_formulas_of_a_sylk_sheet_have_the_names_of_cells(tmp_path):
    data = sylk(
        'C;Y1;X1;K"Name"\r\nC;X2;K"Count"\r\nC;X3;K"Twice"',
        'C;Y2;X1;K"a"\r\nC;X2;K2\r\nC;X3;K4;ERC[-1]*2',
        'C;Y3;X1;K"b"\r\nC;X2;K3\r\nC;X3;ER[-1]C+R2C2',
    )
    with read(data, "a.slk") as book:
        assert rows(book.sheets[0]) == [("Name", "Count", "Twice"), ("a", 2, 4), ("b", 3, None)]
        assert uncached(book) == [("C3", "=C2+$B$2")]
    with read(data, "a.slk", include_formulas=True) as book:
        assert book.sheets[0].formulas == {"C2": "=B2*2", "C3": "=C2+$B$2"}
    assert "[no cached result] =C2+$B$2" in load(tmp_path, data, "a.slk").content


def test_signs_and_notes_of_a_sylk_sheet():
    data = sylk(
        'C;Y1;X1;K"Name"\nC;X2;K"Note"',
        'C;Y2;X1;K"K\x1bNHoln, 5 \x1b(0";A"by hand\x1b :twice"\nC;X2;K"two\x1b :lines"',
        end="\n",
    )
    with read(data, "a.slk") as book:
        assert rows(book.sheets[0])[1] == ("Köln, 5 €", "two\nlines")
        assert book.sheets[0].comments == {"A2": "by hand\ntwice"}


@pytest.mark.parametrize("end", ["\n", "\r", "\r\n"])
def test_the_lines_and_letters_of_a_sylk_file(end):
    data = sylk('C;Y1;X1;K"Ort"', 'C;Y1;X2;K"Zahl"', 'C;Y2;X1;K"Zürich"', "C;Y2;X2;K1", end=end)
    for encoding in ["utf-8", "utf-8-sig", "cp1252"]:
        assert only(data.encode(encoding), "a.slk") == [("Ort", "Zahl"), ("Zürich", 1)]


def test_cells_of_a_sylk_sheet_come_in_any_order():
    data = sylk(
        "C;Y3;X2;K2",
        'C;Y1;X2;K"B"',
        'C;Y2;X1;K"a"',
        'C;Y1;X1;K"A"',
        "C;Y2;X2;K9",
        'C;Y3;X1;K"b"',
        "C;Y2;X2;K1",
    )
    assert only(data, "a.slk") == [("A", "B"), ("a", 1), ("b", 2)]


def test_the_years_of_a_sylk_sheet_can_begin_in_1904():
    data = sylk(*PICTURES, "O;V4", 'C;Y1;X1;K"Day"\r\nC;X2;K"n"', "F;P2;Y2;X1\r\nC;K42797\r\nC;X2;K1")
    assert only(data, "a.slk")[1] == (dt.date(2021, 3, 4), 1)


# --------------------------------------------------------------------------- DIF


def dif(*lines, title="EXCEL", end="\r\n"):
    head = [
        "TABLE",
        "0,1",
        f'"{title}"',
        "VECTORS",
        "0,3",
        '""',
        "TUPLES",
        f"0,{len(lines)}",
        '""',
        "DATA",
        "0,0",
        '""',
    ]
    out = []
    for line in lines:
        out += ["-1,0", "BOT"]
        for value in line:
            out += ["1,0", f'"{value}"'] if isinstance(value, str) else [f"0,{value}", "V"]
    return end.join([*head, *out, "-1,0", "EOD", ""])


def test_a_dif_table_has_its_values(tmp_path):
    data = dif(("Name", "Count", "Price"), ("Nut", 3, 1.5), ('5"" pipe', 4, 0.25))
    assert only(data, "stock.dif") == [("Name", "Count", "Price"), ("Nut", 3, 1.5), ('5" pipe', 4, 0.25)]
    with read(data, "stock.dif") as book:
        assert (book.format, book.sheets[0].name) == ("dif", "stock")
    with read(dif(("a", "b"), (1, 2), title="Lager"), "stock.dif") as book:
        assert book.sheets[0].name == "Lager"
    document = load(tmp_path, data, "stock.dif")
    assert document.metadata["format"] == "dif" and "| Nut | 3 | 1.5 |" in document.content
    ingested, text = passages(tmp_path, data, "stock.dif")
    assert ingested.format == "dif" and "Nut" in text


def test_cells_of_a_dif_table():
    data = dif(
        ("Name", "Value"), ("comma", "@"), ("none", "@"), ("yes", "@"), ("two", "one\nmore"), ("sum", "@")
    )
    for told in ["0,3,25\r\nV", "0,0\r\nNA", "0,1\r\nTRUE", "0,=B2*2\r\nV"]:
        data = data.replace('1,0\r\n"@"', told, 1)
    with read(data, "a.dif") as book:
        assert rows(book.sheets[0]) == [
            ("Name", "Value"),
            ("comma", 3.25),
            ("none", CellError("#N/A")),
            ("yes", True),
            ("two", "one\nmore"),
            ("sum", None),
        ]
        assert uncached(book) == [("B6", "=B2*2")]


# --------------------------------------------------------------------------- Gnumeric

SPACE = 'xmlns:gnm="http://www.gnumeric.org/v10.dtd"'


def style(area, inner="", **said):
    top, left, bottom, right = area
    told = "".join(f' {key}="{value}"' for key, value in said.items())
    return (
        f'<gnm:StyleRegion startCol="{left}" startRow="{top}" endCol="{right}" endRow="{bottom}">'
        f"<gnm:Style{told}>{inner}</gnm:Style></gnm:StyleRegion>"
    )


def cell(row, column, value="", kind=60, **said):
    told = "".join(f' {key}="{text}"' for key, text in said.items())
    told += "" if kind is None else f' ValueType="{kind}"'
    return f'<gnm:Cell Row="{row}" Col="{column}"{told}>{value}</gnm:Cell>'


def line(row, *values):
    kinds = {str: 60, int: 40, float: 40}
    return "".join(cell(row, column, value, kinds[type(value)]) for column, value in enumerate(values))


def sheet(name, *cells, state="VISIBLE", styles="", around="", after=""):
    return (
        f'<gnm:Sheet Visibility="GNM_SHEET_VISIBILITY_{state}"><gnm:Name>{name}</gnm:Name>'
        f"<gnm:Styles>{styles}</gnm:Styles>{around}<gnm:Cells>{''.join(cells)}</gnm:Cells>{after}</gnm:Sheet>"
    )


def gnumeric(*sheets, head="", packed=True):
    text = f'<?xml version="1.0" encoding="UTF-8"?>\n<gnm:Workbook {SPACE}>{head}<gnm:Sheets>{"".join(sheets)}</gnm:Sheets></gnm:Workbook>'
    return gzip.compress(text.encode()) if packed else text


@pytest.mark.parametrize("packed", [True, False])
def test_a_gnumeric_workbook_has_its_values(tmp_path, packed):
    data = gnumeric(
        sheet(
            "Stock",
            line(0, "Part", "Count", "Since", "Ready", "Code"),
            line(1, "Nut &amp; bolt", 3, 44259),
            cell(1, 3, "TRUE", 20),
            cell(1, 4, "00123"),
            line(2, "Pipe", 4.5),
            cell(2, 2, "44260", 40, ValueFormat="yyyy-mm-dd"),
            cell(2, 3, "FALSE", 20),
            cell(2, 4, "#N/A", 50),
            styles=style((1, 2, 1, 2), Format="yyyy-mm-dd") + style((2, 0, 90, 90), Format="General"),
        ),
        sheet("Other", line(0, "a", "b"), line(1, 1, 2)),
        packed=packed,
    )
    with read(data, "stock.gnumeric") as book:
        assert (book.format, [one.name for one in book.sheets]) == ("gnumeric", ["Stock", "Other"])
        assert rows(book.sheets[0]) == [
            ("Part", "Count", "Since", "Ready", "Code"),
            ("Nut & bolt", 3, dt.date(2021, 3, 4), True, "00123"),
            ("Pipe", 4.5, dt.date(2021, 3, 5), False, CellError("#N/A")),
        ]
    document = load(tmp_path, data, "stock.gnumeric")
    assert document.metadata["format"] == "gnumeric"
    assert "| Nut & bolt | 3 | 2021-03-04 | TRUE | 00123 |" in document.content
    ingested, text = passages(tmp_path, data, "stock.gnumeric")
    assert ingested.format == "gnumeric" and "Pipe" in text and "2021-03-05" in text


def test_what_a_gnumeric_workbook_hides_is_told_as_hidden(tmp_path):
    lines = '<gnm:Cols><gnm:ColInfo No="1" Count="2" Hidden="1"/></gnm:Cols><gnm:Rows><gnm:RowInfo No="2" Hidden="1"/></gnm:Rows>'
    data = gnumeric(
        sheet(
            "Shown",
            line(0, "Name", "x", "y", "Count"),
            line(1, "a", "hush", "hush", 1),
            line(2, "unseen", "x", "y", 2),
            line(3, "c", "x", "y", 3),
            around=lines,
        ),
        sheet("Kept", line(0, "a", "b"), line(1, "hidden sheet", 2), state="HIDDEN"),
        sheet("Away", line(0, "a", "b"), line(1, "hidden sheet", 2), state="VERY_HIDDEN"),
    )
    with read(data, "a.gnumeric") as book:
        assert [one.state for one in book.sheets] == ["visible", "hidden", "veryHidden"]
        assert (book.sheets[0].hidden_rows, book.sheets[0].hidden_columns) == ((3,), ("B", "C"))
    text = load(tmp_path, data, "a.gnumeric").content
    assert "| a | 1 |" in text
    assert not any(word in text for word in ("hush", "unseen", "hidden sheet"))


def test_formulas_of_a_gnumeric_workbook_have_no_results(tmp_path):
    """The file does not hold them. Cells share a formula by its number."""
    data = gnumeric(
        sheet(
            "S",
            line(0, "n", "twice"),
            line(1, 2),
            cell(1, 1, "=A2*2+$A$2", None, ExprID="1"),
            line(2, 3),
            cell(2, 1, "", None, ExprID="1"),
            line(3, 4),
            cell(3, 1, "=sum(A2:A4)", None),
        )
    )
    with read(data, "a.gnumeric") as book:
        assert rows(book.sheets[0]) == [("n", "twice"), (2, None), (3, None), (4, None)]
        assert uncached(book) == [
            ("B2", "=A2*2+$A$2"),
            ("B3", "=A3*2+$A$2"),
            ("B4", "=sum(A2:A4)"),
        ]
    document = load(tmp_path, data, "a.gnumeric")
    assert "| 3 | [no cached result] =A3*2+$A$2 |" in document.content


def test_a_protected_sylk_sheet_keeps_its_hidden_formulas_to_itself(tmp_path):
    cells = 'C;Y1;X1;K"Name"\r\nC;X2;K"Price"\r\nC;Y2;X1;K"a"\r\nC;X2;K4;EPURCHASE*2;H\r\nC;Y3;X1;K"b"\r\nC;X2;EMARGIN+1;H'
    path = tmp_path / "a.slk"
    for guard, unseen in (("O;P\r\n", ["B2", "B3"]), ("", [])):
        path.write_text(sylk(guard + cells))
        with read(path.read_bytes(), "a.slk") as book:
            assert rows(book.sheets[0]) == [("Name", "Price"), ("a", 4), ("b", None)]
            assert book._unseen().get("a", [[], []])[1] == unseen
        document = doctwill.load(path, include_formulas=True)
        listed = [one["cell"] for one in document.metadata.get("formulas", [])]
        assert listed == ([] if unseen else ["B2", "B3"])
        found = " ".join(chunk["text"] for result in doctwill.ingest(path) for chunk in result.chunks)
        assert ["MARGIN" in document.content, "MARGIN" in found] == [not unseen] * 2


def test_each_cell_of_an_array_has_its_formula():
    """The file names only the first one, and a blank cell would look like one without a value."""
    data = gnumeric(
        sheet(
            "S",
            line(0, "n", "a", "b"),
            line(1, 2),
            cell(1, 1, "=A2*{1,2}", None, Rows="2", Cols="2"),
            line(2, 3),
        )
    )
    with read(data, "a.gnumeric") as book:
        assert uncached(book) == [(place, "=A2*{1,2}") for place in ("B2", "C2", "B3", "C3")]


def test_merged_cells_links_and_notes_of_a_gnumeric_workbook():
    link = '<gnm:HyperLink type="GnmHLinkURL" target="https://example.com/a" tip=""/>'
    place = '<gnm:HyperLink type="GnmHLinkCurWB" target="Other!A1"/>'
    data = gnumeric(
        sheet(
            "S",
            line(0, "Year", "", "Sum"),
            line(1, "a", "b", "c"),
            line(2, 1, 2, 3),
            styles=style((1, 0, 1, 0), link) + style((1, 1, 1, 1), place),
            after=(
                "<gnm:MergedRegions><gnm:Merge>A1:B1</gnm:Merge></gnm:MergedRegions>"
                '<gnm:Objects><gnm:CellComment ObjectBound="C3:C3" Author="me" Text="as of May"/></gnm:Objects>'
            ),
        ),
        sheet("Other", line(0, "a", "b"), line(1, 1, 2)),
    )
    with read(data, "a.gnumeric") as book:
        first = book.sheets[0]
        assert first.merges == ("A1:B1",)
        assert first.links == {"A2": "https://example.com/a", "B2": "#Other!A1"}
        assert first.comments == {"C3": "as of May"}


def test_raised_letters_of_a_gnumeric_workbook():
    data = gnumeric(
        sheet(
            "S",
            line(0, "Size", "n"),
            cell(1, 0, "10 m2", ValueFormat="@[superscript=1:4:5]"),
            cell(1, 1, "1", 40),
        )
    )
    assert only(data, "a.gnumeric")[1] == ("10 m²", 1)


def test_a_workbook_of_the_first_gnumeric():
    """Its cells have their style inside, and nothing says what kind of value they hold."""

    def old(row, column, value):
        return (
            f'<gmr:Cell Col="{column}" Row="{row}">\n<gmr:Style Format="0.00"><gmr:Font Bold="1">Helvetica</gmr:Font></gmr:Style>\n'
            f"<gmr:Content>{value}</gmr:Content>\n</gmr:Cell>"
        )

    cells = (
        old(0, 0, "Name")
        + old(0, 1, "Count")
        + old(1, 1, "=1+1")
        + old(1, 0, "a")
        + old(2, 0, "b")
        + old(2, 1, "7.5")
    )
    data = (
        '<?xml version="1.0"?>\n<gmr:Workbook xmlns:gmr="http://www.gnome.org/gnumeric/v2"><gmr:Sheets><gmr:Sheet>'
        f"<gmr:Name>Old</gmr:Name><gmr:Cells>{cells}</gmr:Cells></gmr:Sheet></gmr:Sheets></gmr:Workbook>"
    )
    with read(data, "a.gnumeric") as book:
        assert rows(book.sheets[0]) == [("Name", "Count"), ("a", None), ("b", 7.5)]


def test_a_gnumeric_workbook_that_is_cut_keeps_what_is_there(tmp_path):
    text = gnumeric(sheet("S", *(line(row, f"name {row}", row) for row in range(400))), packed=False)
    for data in [text[: len(text) // 2], gzip.compress(text.encode())[:-900]]:
        with read(data, "a.gnumeric") as book:
            assert any("ends early" in warning for warning in book.warnings)
            assert rows(book.sheets[0])[1] == ("name 1", 1)
        document = load(tmp_path, data, "a.gnumeric")
        assert "| name 1 | 1 |" in document.content
        assert any("ends early" in warning for warning in document.warnings)


def test_drawings_of_a_gnumeric_workbook_are_told(tmp_path):
    drawing = '<gnm:Objects><gnm:SheetObjectGraph ObjectBound="A1:B2"><a>words</a></gnm:SheetObjectGraph></gnm:Objects>'
    data = gnumeric(sheet("S", line(0, "a", "b"), line(1, 1, 2), after=drawing))
    document = load(tmp_path, data, "a.gnumeric")
    assert any("not read: 1 drawing." in warning for warning in document.warnings)


# --------------------------------------------------------------------------- names, limits and size

KINDS = {
    "slk": sylk('C;Y1;X1;K"Part"', 'C;X2;K"Count"', 'C;Y2;X1;K"Bolt"', "C;X2;K42"),
    "dif": dif(("Part", "Count"), ("Bolt", 42)),
    "gnumeric": gnumeric(sheet("S", line(0, "Part", "Count"), line(1, "Bolt", 42))),
}


@pytest.mark.parametrize("name", ["a.slk", "a.xls", "a.xlsx", "a.gnumeric", None])
@pytest.mark.parametrize("kind", KINDS)
def test_the_content_tells_the_format_and_not_the_name(tmp_path, kind, name):
    with read(KINDS[kind], name) as book:
        assert (book.format, rows(book.sheets[0])) == (kind, [("Part", "Count"), ("Bolt", 42)])
    document = load(tmp_path, KINDS[kind], name or "a")
    assert document.metadata["format"] == kind and "| Bolt | 42 |" in document.content


def test_names_that_say_text_stay_text(tmp_path):
    for kind in ("slk", "dif"):
        document = load(tmp_path, KINDS[kind], "a.txt")
        assert document.metadata["format"] == "txt"
    with read(KINDS["slk"], "a.csv") as book:
        assert book.format == "csv"


@pytest.mark.parametrize("name", ["a.csv", "a.xls"])
def test_a_list_of_ids_and_prices_is_no_sylk_file(tmp_path, name):
    document = load(tmp_path, "ID;Preis;Menge\nA;2,50;4\nB;0,75;30\nC;Kabel;7\n", name)
    assert document.metadata["format"] == "csv" and "| A | 2,50 | 4 |" in document.content


@pytest.mark.parametrize("name", ["a.slk", "a.dif", "a.gnumeric"])
def test_what_is_no_workbook_of_these_is_refused(tmp_path, name):
    with pytest.raises(InvalidWorkbookError):
        read(bytes(range(256)) * 4, name)
    with pytest.raises(doctwill.DocumentError):
        load(tmp_path, bytes(range(256)) * 4, name)


def test_limits_of_these_workbooks():
    for kind, name in (("slk", "a.slk"), ("dif", "a.dif"), ("gnumeric", "a.gnumeric")):
        with pytest.raises(WorkbookLimitError) as caught:
            read(KINDS[kind], name, limits=WorkbookLimits(max_cells=3))
        assert caught.value.limit == "max_cells"
    # A small file that is large without its packing
    bomb = gnumeric(sheet("S", line(0, "a", "b"), " " * (3 << 20)))
    with pytest.raises(WorkbookLimitError) as caught:
        read(bomb, "a.gnumeric", limits=WorkbookLimits(max_total_bytes=1 << 20))
    assert caught.value.limit == "max_total_bytes"


def test_one_hundred_thousand_cells_take_no_time(tmp_path):
    count = 100_000
    hidden = "".join(f'<gnm:RowInfo No="{row}" Hidden="1"/>' for row in range(0, count, 2))
    styles = "".join(style((row, 0, row, 0), Format=f"0.{'0' * (row % 9)}") for row in range(count // 2))
    cases = {
        "a.slk": sylk(*(f"F;P0;Y{row};X1\nC;K{row}" for row in range(count, 0, -1)), end="\n"),
        "b.slk": sylk(*(f'C;Y{row};X1;K"{row}' for row in range(1, count)), *("F;W1 1 0",) * count, end="\n"),
        "a.dif": dif(*((row,) for row in range(count))),
        # Texts that nothing closes
        "b.dif": dif(*((row,) for row in range(count))).replace("V", '"'),
        "c.dif": dif(*(("x",) for row in range(count))).replace('x"', "x"),
        "a.gnumeric": gnumeric(
            sheet(
                "S",
                *(line(row, row) for row in range(count)),
                styles=styles,
                around=f"<gnm:Rows>{hidden}</gnm:Rows>",
            )
        ),
        "b.gnumeric": gnumeric(
            sheet("S", *(cell(row, 0, "=A1" if row == 0 else "", None, ExprID="1") for row in range(count)))
        ),
        "c.gnumeric": gnumeric(
            sheet("S", line(0, "a"), styles=style((0, 0, 1 << 24, 1 << 14), Format="0.0") * count)
        ),
        "d.gnumeric": gnumeric(
            sheet("S", *(cell(row, 0, "=A1", None, Rows=1 << 24, Cols=1 << 24) for row in range(9)))
        ),
    }
    for name, data in cases.items():
        start = time.process_time()
        with read(data, name) as book:
            assert len(book.sheets) == 1
        load(tmp_path, data, name)
        assert time.process_time() - start < 20, name
