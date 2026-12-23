"""read_workbook() goes by what a file holds, as load() does. Web programs write tables as a web page, as Excel 2003 XML, as
a web archive or as plain text, and give the file the name .xls, because Excel opens them all."""

import datetime as dt
import gzip
import io
import subprocess
from email.message import EmailMessage
from email.policy import SMTP

import doctwill
import pytest
from doctwill import read_workbook
from doctwill.workbook.model import CellError, InvalidWorkbookError, WorkbookError


@pytest.fixture(autouse=True)
def alone(monkeypatch):
    monkeypatch.setattr(subprocess, "Popen", lambda *_, **__: pytest.fail("another program was started"))


def read(data, name="report.xls", **options):
    return read_workbook(data.encode() if isinstance(data, str) else data, filename=name, **options)


def values(table):
    return [row.values for row in table.iter_rows()]


def only(data, name="report.xls", **options):
    """The one table of the one sheet, with its rows."""
    with read(data, name, **options) as book:
        assert len(book.sheets) == 1
        (table,) = book.sheets[0].tables
        return table, values(table)


# --------------------------------------------------------------------------- Excel 2003 XML

SPACES = 'xmlns="urn:schemas-microsoft-com:office:spreadsheet" xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"'


def cells(*line, attributes=""):
    """A row of cells: text, numbers, or whole elements."""

    def one(value):
        if isinstance(value, str) and value.startswith("<"):
            return value
        kind = "String" if isinstance(value, str) else "Number"
        return f'<Cell><Data ss:Type="{kind}">{value}</Data></Cell>'

    return f"<Row{attributes}>{''.join(map(one, line))}</Row>"


def sheets_2003(*sheets, styles="", head=""):
    inner = "".join(
        f'<Worksheet ss:Name="{name}"{own}><Table>{"".join(rows)}</Table>{after}</Worksheet>'
        for name, own, rows, after in sheets
    )
    return f'<?xml version="1.0"?>\n<Workbook {SPACES}>{head}<Styles>{styles}</Styles>{inner}</Workbook>'


def sheet_2003(*rows, styles="", after=""):
    return sheets_2003(("Data", "", rows, after), styles=styles)


STYLES = (
    '<Style ss:ID="Default"><NumberFormat/></Style>'
    '<Style ss:ID="day"><NumberFormat ss:Format="yyyy\\-mm\\-dd"/></Style>'
    '<Style ss:ID="also" ss:Parent="day"/>'
    '<Style ss:ID="price"><NumberFormat ss:Format="Standard"/></Style>'
    '<Style ss:ID="over"><Alignment ss:Horizontal="CenterAcrossSelection"/></Style>'
    '<Style ss:ID="secret"><Protection ss:HideFormula="1"/></Style>'
)


def typed(kind, value, **attributes):
    told = "".join(f' ss:{key}="{value}"' for key, value in attributes.items())
    return f'<Cell{told}><Data ss:Type="{kind}">{value}</Data></Cell>'


def test_values_of_excel_2003_xml_have_their_types():
    table, rows = only(
        sheet_2003(
            cells("Part", "Count", "Price", "Since", "Ready", "Code"),
            cells(
                "Nut",
                3,
                typed("Number", "1234.5", StyleID="price"),
                typed("DateTime", "2021-03-04T00:00:00.000", StyleID="day"),
                typed("Boolean", "1"),
                "00123",
            ),
            cells(
                "Bolt",
                4,
                typed("Number", "2", StyleID="price"),
                typed("DateTime", "2021-03-05T00:00:00.000", StyleID="also"),
                typed("Boolean", "0"),
                "00124",
            ),
            styles=STYLES,
        )
    )
    assert [column.name for column in table.columns] == ["Part", "Count", "Price", "Since", "Ready", "Code"]
    assert rows == [
        ("Nut", 3, 1234.5, dt.date(2021, 3, 4), True, "00123"),
        ("Bolt", 4, 2, dt.date(2021, 3, 5), False, "00124"),
    ]
    assert table.columns[2].number_format == "#,##0.00"


def test_places_of_excel_2003_xml():
    """Rows and cells can name their place, stand for several and hide."""
    data = sheets_2003(
        (
            "Shown",
            "",
            [
                '<Column/><Column ss:Hidden="1"/>',
                cells("Name", "Secret", "Q1", "Q2"),
                cells("A", "x", 1, 2),
                cells("B", "y", 3, 4, attributes=' ss:Hidden="1"'),
                cells(
                    "C",
                    '<Cell ss:Index="4"><Data ss:Type="Number">9</Data></Cell>',
                    attributes=' ss:Index="5"',
                ),
                cells("D", "z", 7, 8),
            ],
            "",
        ),
        (
            "Kept",
            "",
            [cells("a", "b"), cells(1, 2)],
            "<WorksheetOptions><Visible>SheetHidden</Visible></WorksheetOptions>",
        ),
    )
    with read(data) as book:
        assert (book.format, [(sheet.name, sheet.state) for sheet in book.sheets]) == (
            "xml",
            [("Shown", "visible"), ("Kept", "hidden")],
        )
        sheet = book.sheets[0]
        found = [(row.number, row.hidden, row.values) for table in sheet.tables for row in table.iter_rows()]
        assert (2, False, ("A", "x", 1, 2)) in found and (3, True, ("B", "y", 3, 4)) in found
        assert found[-2:] == [(5, False, ("C", None, None, 9)), (6, False, ("D", "z", 7, 8))]
        assert (sheet.hidden_rows, sheet.hidden_columns) == ((3,), ("B",))
        assert not book.warnings


def test_a_heading_over_several_columns_of_excel_2003_xml():
    heading = '<Cell ss:MergeAcross="1"><Data ss:Type="String">Sold</Data></Cell>'
    lines = [cells("", heading), cells("Year", "Nuts", "Bolts"), cells("a", 1, 2), cells("b", 3, 4)]
    lines[0] = cells('<Cell ss:MergeDown="1"><Data ss:Type="String">Year</Data></Cell>', heading)
    lines[1] = cells('<Cell ss:Index="2"><Data ss:Type="String">Nuts</Data></Cell>', "Bolts")
    table, rows = only(sheet_2003(*lines))
    assert [column.name for column in table.columns] == ["Year", "Sold/Nuts", "Sold/Bolts"]
    assert rows == [("a", 1, 2), ("b", 3, 4)]


def test_formulas_notes_and_links_of_excel_2003_xml():
    total = '<Cell ss:Formula="=SUM(R[-2]C:R[-1]C)"><Data ss:Type="Number">3</Data></Cell>'
    blank = '<Cell ss:Formula="=R1C1&amp;&quot;R1C1&quot;"/>'
    noted = '<Cell><Data ss:Type="String">a</Data><Comment ss:Author="X"><ss:Data>from <B>us</B></ss:Data></Comment></Cell>'
    linked = '<Cell ss:HRef="https://example.org/b"><Data ss:Type="String">b</Data></Cell>'
    data = sheet_2003(
        cells("Name", "Sum"), cells(noted, 1), cells(linked, 2), cells("Total", total), cells("Rest", blank)
    )
    with read(data, include_formulas=True) as book:
        sheet = book.sheets[0]
        assert sheet.formulas == {"B4": "=SUM(B2:B3)", "B5": '=$A$1&"R1C1"'}
        assert sheet.comments == {"A2": "from us"}
        assert sheet.links == {"A3": "https://example.org/b"}
        assert values(sheet.tables[0])[2] == ("Total", 3)
        assert [cell.cell for cell in sheet.tables[0].uncached_formulas] == ["B5"]


def test_a_formula_that_excel_2003_xml_hides_stays_hidden():
    secret = '<Cell ss:StyleID="secret" ss:Formula="=1+1"><Data ss:Type="Number">2</Data></Cell>'
    rows = [cells("Name", "Sum"), cells("a", secret), cells("b", 5)]
    options = "<WorksheetOptions><ProtectContents>True</ProtectContents></WorksheetOptions>"
    data = sheets_2003(("Data", ' ss:Protected="1"', rows, options), styles=STYLES)
    with read(data, include_formulas=True) as book:
        assert values(book.sheets[0].tables[0]) == [("a", 2), ("b", 5)]
        assert book._unseen() == {"Data": [[], ["B2"]]}


def test_excel_2003_xml_that_ends_early_gives_what_it_holds():
    data = sheet_2003(cells("Name", "Count"), cells("a", 1), cells("b", 2), cells("c", 3))
    with read(data[: data.index(">c<")]) as book:
        assert values(book.sheets[0].tables[0])[:2] == [("a", 1), ("b", 2)]
        assert book.warnings == ("The workbook ends early. What follows is missing.",) and book.incomplete


def test_names_of_signs_that_only_a_web_page_knows():
    _, rows = only(
        sheet_2003(cells("Name", "Count"), cells("caf&eacute; &amp; bar", 1), cells("b&nbsp;c", 2))
    )
    assert [line[0] for line in rows] == ["café & bar", "b\xa0c"]


def test_dates_of_excel_2003_xml_are_counted_from_1904():
    head = "<ExcelWorkbook><Date1904/></ExcelWorkbook>"
    rows = [
        cells("Day"),
        *(cells(typed("DateTime", f"2021-03-0{day}T00:00:00.000", StyleID="day")) for day in (4, 5)),
    ]
    _, found = only(sheets_2003(("Data", "", rows, ""), styles=STYLES, head=head))
    assert found == [(dt.date(2021, 3, 4),), (dt.date(2021, 3, 5),)]


# --------------------------------------------------------------------------- web pages


def page(body, head=""):
    return f"<html><head><meta charset=utf-8>{head}</head><body>{body}</body></html>"


def grid(*rows, attributes=""):
    inner = "".join(
        f"<tr>{''.join(c if c.startswith('<t') else f'<td>{c}</td>' for c in row)}</tr>" for row in rows
    )
    return f"<table{attributes}>{inner}</table>"


def test_fields_of_a_page_have_the_types_of_plain_text():
    """A column of numbers holds numbers. One of codes with leading zeros stays text, as in CSV."""
    lines = [("Part", "Count", "Price", "Since", "Code"), ("Nut", "3", "1.25", "2021-03-04", "00123")]
    lines += [("Bolt", "4", "2", "2021-03-05", "12")]
    expected = [
        ("Nut", 3, 1.25, dt.date(2021, 3, 4), "00123"),
        ("Bolt", 4, 2, dt.date(2021, 3, 5), "12"),
    ]
    table, rows = only(page(grid(*lines)))
    assert ([column.name for column in table.columns], rows) == (list(lines[0]), expected)
    text = "\n".join(",".join(line) for line in lines)
    assert only(text, "report.csv")[1] == expected


def test_marks_of_excel_in_a_page_tell_the_value():
    """Excel writes the value beside the text that its format shows, and the format as a style."""
    head = (
        '<style><!--table {mso-displayed-decimal-separator:"\\.";}\n td {mso-number-format:General;}\n'
        ' .day {mso-number-format:"yyyy\\\\-mm\\\\-dd";}\n .price {mso-number-format:"\\0022$\\0022\\#\\,\\#\\#0\\.00";}\n'
        ' .code {mso-number-format:"\\@";}\n--></style>'
    )
    rows = [
        ("Name", "Day", "Price", "Code", "Share", "Ready", "State"),
        (
            "<td>a</td>",
            '<td class=day x:num="44259">2021-03-04</td>',
            '<td class=price x:num="1234.5">$1,234.50</td>',
            "<td class=code>12</td>",
            "<td style='mso-number-format:Percent' x:num=\"0.125\">12.50%</td>",
            '<td x:bool="TRUE">TRUE</td>',
            '<td x:err="#DIV/0!">#DIV/0!</td>',
        ),
        (
            "<td>b</td>",
            '<td class="x day" x:num="44260">2021-03-05</td>',
            "<td class=price x:num>7</td>",
            "<td class=code>13</td>",
            '<td x:num="0.5">0.5</td>',
            '<td x:bool="FALSE">FALSE</td>',
            '<td x:err="#N/A">#N/A</td>',
        ),
    ]
    table, found = only(page(grid(*rows), head))
    assert found == [
        ("a", dt.date(2021, 3, 4), 1234.5, "12", 0.125, True, CellError("#DIV/0!")),
        ("b", dt.date(2021, 3, 5), 7, "13", 0.5, False, CellError("#N/A")),
    ]
    assert (table.columns[2].number_format, table.columns[4].number_format) == ('"$"#,##0.00', "0.00%")


def test_text_that_looks_like_a_number_stays_text():
    rows = [("Id", "Phone"), ("<td x:str>12</td>", "5551234"), ("<td x:str>13</td>", "5551235")]
    assert only(page(grid(*rows)))[1] == [("12", 5551234), ("13", 5551235)]
    rows = [("Id", "Count"), ("12", "<td x:num>5</td>"), ("13", "<td x:num>6</td>")]
    assert only(page(grid(*rows, attributes=" x:str")))[1] == [("12", 5), ("13", 6)]
    rows = [
        ("Id",),
        ("<td style='vnd.ms-excel.numberformat:@'>0012</td>",),
        ("<td style='mso-number-format:\"\\@\"'>13</td>",),
    ]
    assert only(page(grid(*rows)))[1] == [("0012",), ("13",)]


def test_cells_of_a_page_span_rows_and_columns():
    rows = [
        ("<td rowspan=2>Year</td>", "<td colspan=2>Sold</td>"),
        ("Nuts", "Bolts"),
        ("<td rowspan=2>2020</td>", "1", "2"),
        ("3", "4"),
        ("2021", "5", "6"),
    ]
    with read(page(grid(*rows))) as book:
        sheet = book.sheets[0]
        assert sorted(sheet.merges) == ["A1:A2", "A3:A4", "B1:C1"]
        table = sheet.tables[0]
        assert [column.name for column in table.columns] == ["Year", "Sold/Nuts", "Sold/Bolts"]
        assert values(table) == [(2020, 1, 2), (2020, 3, 4), (2021, 5, 6)]


def test_the_sheet_has_the_name_that_the_page_gives():
    named = (
        "<!--[if gte mso 9]><xml><x:ExcelWorkbook><x:ExcelWorksheets><x:ExcelWorksheet><x:Name>Parts &amp; prices</x:Name>"
        "</x:ExcelWorksheet></x:ExcelWorksheets></x:ExcelWorkbook></xml><![endif]-->"
    )
    body = grid(("a", "b"), ("1", "2"))
    with read(page(body, named)) as book:
        assert (book.format, book.sheets[0].name) == ("html", "Parts & prices")
    with read(page(body), "stock 2021.xls") as book:
        assert book.sheets[0].name == "stock 2021"


def test_words_around_the_tables_of_a_page_have_rows_of_their_own():
    first = grid(("Name", "Count"), ("a", "1"), ("b", "2"))
    second = grid(("Town", "People"), ("X", "10"), ("Y", "20"))
    body = f"<h1>Stock <sup>1</sup></h1><div><p>All parts</p>{first}</div><p>By town</p><center>{second}</center><p>End</p>"
    with read(page(body)) as book:
        tables = book.sheets[0].tables
        assert [values(table) for table in tables[:2]] == [[("a", 1), ("b", 2)], [("X", 10), ("Y", 20)]]
        assert [title.text for title in tables[0].title_rows] == ["Stock ¹", "All parts"]
        assert [title.text for title in tables[1].title_rows] == ["By town"]


def test_a_table_that_places_others_is_unwrapped():
    inner = grid(("Name", "Count"), ("a", "1"), ("b", "2"))
    body = f"<table><tr><td><b>Stock</b></td></tr><tr><td>{inner}</td></tr></table>"
    table, rows = only(page(body))
    assert ([column.name for column in table.columns], rows) == (["Name", "Count"], [("a", 1), ("b", 2)])


def test_a_table_inside_a_cell_follows_the_outer_one():
    inner = grid(("Size", "Left"), ("S", "1"), ("M", "2"))
    body = grid(("Name", "Sizes"), ("a", f"<td>see below {inner}</td>"), ("b", "none"))
    with read(page(body)) as book:
        tables = book.sheets[0].tables
        assert [values(table) for table in tables] == [
            [("a", "see below"), ("b", "none")],
            [("S", 1), ("M", 2)],
        ]


def test_raised_and_lowered_text_of_a_page_is_plain():
    cells = "<tr><td>10<sup>3</sup></td><td>H<sub>2</sub>O</td></tr><tr><td>5</td><td>x</td></tr>"
    text = page(
        f"<p>Area in km<sup>2</sup></p><table><caption>CO<sub>2</sub></caption><tr><th>a<sup>(b)</sup></th><th>c</th></tr>{cells}</table>"
    )
    with read(text) as book:
        (table,) = book.sheets[0].tables
        assert [title.text for title in table.title_rows] == ["Area in km²", "CO₂"]
        assert table.columns[0].name == "a^(b)"
        assert values(table) == [("10³", "H₂O"), (5, "x")]


def test_links_of_a_page_stand_with_their_cells():
    rows = [
        ("Name", "Count"),
        ('<td><a href="https://example.org/a?b=1&amp;c=2">a</a></td>', "1"),
        ('<td><a href="javascript:go()">b</a></td>', "2"),
        ('<td><a href="#top">c</a></td>', "3"),
    ]
    with read(page(grid(*rows))) as book:
        assert book.sheets[0].links == {"A2": "https://example.org/a?b=1&c=2"}


def test_what_a_page_hides_stays_out_and_is_told():
    head = "<style>.gone { display: none }</style>"
    rows = (
        "<tr><td>Name</td><td>Count</td></tr><tr><td>a <span style='display:none'>SECRET</span></td><td>1</td></tr>"
        "<tr style='display:none'><td>SECRET</td><td>2</td></tr><tr class=gone><td>SECRET</td><td>3</td></tr>"
        "<tr><td>b</td><td style='visibility:hidden'>SECRET</td></tr><tr><td>c</td><td>4</td></tr>"
    )
    hidden = "<table><colgroup><col><col style='display:none'><col></colgroup><tr><td>x</td><td>SECRET</td><td>y</td></tr>"
    hidden += "<tr><td>1</td><td>SECRET</td><td>2</td></tr></table>"
    body = f"<div hidden><p>SECRET</p></div><table>{rows}</table>{hidden}<!-- SECRET -->"
    with read(page(body, head)) as book:
        found = [line for table in book.sheets[0].tables for line in values(table)]
        names = [column.name for table in book.sheets[0].tables for column in table.columns]
        assert "SECRET" not in repr((found, names, book.sheets[0].merges))
        assert found[:3] == [("a", 1), ("b", None), ("c", 4)]
        assert book.warnings == ("Left out 6 hidden parts of the page that nothing on it shows.",)


def test_a_page_that_only_names_its_sheets_is_refused():
    head = (
        '<meta name="Excel Workbook Frameset"><xml><x:ExcelWorkbook><x:ExcelWorksheets><x:ExcelWorksheet><x:Name>A</x:Name>'
        '<x:WorksheetSource HRef="a_files/sheet001.htm"/></x:ExcelWorksheet></x:ExcelWorksheets></x:ExcelWorkbook></xml>'
    )
    with pytest.raises(WorkbookError, match="only names the sheets of a workbook"):
        read(f"<html><head>{head}</head><frameset><frame src='a_files/sheet001.htm'></frameset></html>")


# --------------------------------------------------------------------------- web archives


def archive(*parts):
    """A web archive, as Excel writes it: (address, type, text) of each part."""
    out = [b'MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary="----=_Part"\r\n\r\n']
    for address, kind, text in parts:
        part = EmailMessage(policy=SMTP)
        if isinstance(text, bytes):
            part.set_content(text, "image", kind)
        else:
            part.set_content(text, subtype=kind, cte="quoted-printable")
        part["Content-Location"] = f"file:///C:/8A4B/{address}"
        out.append(b"------=_Part\r\n" + part.as_bytes() + b"\r\n")
    return b"".join(out) + b"------=_Part--\r\n"


def book_page(*sheets):
    inner = "".join(
        f'<x:ExcelWorksheet><x:Name>{name}</x:Name><x:WorksheetSource HRef="Book_files/{source}"/>{own}</x:ExcelWorksheet>'
        for name, source, own in sheets
    )
    inner = f"<xml><x:ExcelWorkbook><x:ExcelWorksheets>{inner}</x:ExcelWorksheets></x:ExcelWorkbook></xml>"
    return f"<html><head><!--[if gte mso 9]>{inner}<![endif]--></head></html>"


def test_a_web_archive_holds_a_page_for_each_sheet():
    hidden = "<x:WorksheetOptions><x:Visible>SheetHidden</x:Visible></x:WorksheetOptions>"
    data = archive(
        ("Book.htm", "html", book_page(("First", "sheet001.htm", ""), ("Second", "sheet002.htm", hidden))),
        ("Book_files/stylesheet.css", "css", '.xl1 {mso-number-format:"yyyy\\-mm\\-dd";}'),
        ("Book_files/tabstrip.htm", "html", page("<p>tabs</p>")),
        ("Book_files/sheet002.htm", "html", page(grid(("c", "d"), ("3", "4")))),
        (
            "Book_files/sheet001.htm",
            "html",
            page(grid(("Day", "b"), ('<td class=xl1 x:num="44259">2021-03-04</td>', "2"))),
        ),
    )
    with read(data) as book:
        assert (book.format, [(sheet.name, sheet.state) for sheet in book.sheets]) == (
            "eml",
            [("First", "visible"), ("Second", "hidden")],
        )
        assert [values(sheet.tables[0]) for sheet in book.sheets] == [[(dt.date(2021, 3, 4), 2)], [(3, 4)]]
        assert not book.warnings


def test_load_leaves_out_the_hidden_sheets_of_a_web_archive(tmp_path):
    hidden = "<x:WorksheetOptions><x:Visible>{}</x:Visible></x:WorksheetOptions>"
    names = [("First", "sheet001.htm", ""), ("SECRET", "sheet002.htm", hidden.format("SheetHidden"))]
    names += [
        ("SECRET", "sheet003.htm", hidden.format("SheetVeryHidden")),
        ("Last", "sheet004.htm", hidden.format("SheetVisible")),
    ]
    data = archive(
        ("Book.htm", "html", book_page(*names)),
        ("Book_files/sheet001.htm", "html", page(grid(("a", "b"), ("1", "2")) + "<img src=image002.png>")),
        (
            "Book_files/sheet002.htm",
            "html",
            page("<p>SECRET</p><img src=image001.png><img src=image002.png>"),
        ),
        ("Book_files/sheet003.htm", "html", page(grid(("SECRET", "c"), ("3", "4")))),
        ("Book_files/sheet004.htm", "html", page("<p>The end</p>")),
        ("Book_files/image001.png", "png", b"\x89PNG\r\n\x1a\n" + bytes(40)),
        ("Book_files/image002.png", "png", b"\x89PNG\r\n\x1a\n" + bytes(41)),
    )
    for name in ("a.xls", "a.eml"):
        document = doctwill.load_bytes(name, data)
        assert document.metadata["format"] == "eml"
        assert "| 1 | 2 |" in document.content and "The end" in document.content
        assert "SECRET" not in document.content and "image001" not in document.content
        assert "image002.png" in document.content
        assert document.metadata["hidden_content"] == {"sheets": 2, "pictures": 1}
        (tmp_path / name).write_bytes(data)
        (given,) = doctwill.ingest(tmp_path / name)
        passages = [text for text, _ in given.records()]
        assert "The end" in repr(passages) and "SECRET" not in repr(passages)
    # A mail can hold a page of the same name.
    plain = archive(
        ("Book.htm", "html", page("<p>one</p>")), ("Book_files/sheet002.htm", "html", page("<p>two</p>"))
    )
    assert "two" in doctwill.load_bytes("a.xls", plain).content


def test_a_web_archive_of_one_page():
    data = archive(("report.htm", "html", page(grid(("a", "b"), ("1", "2")))))
    with read(data) as book:
        assert (book.sheets[0].name, values(book.sheets[0].tables[0])) == ("report", [(1, 2)])


# --------------------------------------------------------------------------- by content, not by name

TABLE = [("Name", "Count"), ("a", 1), ("b", 2)]
HTML = page(grid(*[tuple(map(str, line)) for line in TABLE]))
XML = sheet_2003(*[cells(*line) for line in TABLE])
TABS = "\n".join("\t".join(map(str, line)) for line in TABLE)
COMMAS = "\n".join(",".join(map(str, line)) for line in TABLE)


@pytest.mark.parametrize("name", ["a.xls", "a.xlsx", "a.xlsm", "a.xlt", "a.xltx"])
@pytest.mark.parametrize(
    "data, kind",
    [(HTML, "html"), (XML, "xml"), (archive(("a.htm", "html", HTML)), "eml"), (TABS, "tsv"), (COMMAS, "csv")],
    ids=["html", "xml", "mhtml", "tabs", "commas"],
)
def test_what_a_workbook_holds_decides(name, data, kind, tmp_path):
    path = tmp_path / name
    path.write_bytes(data.encode() if isinstance(data, str) else data)
    with read_workbook(path) as book, open(path, "rb") as stream, read_workbook(stream) as again:
        assert (book.format, values(book.sheets[0].tables[0])) == (kind, TABLE[1:])
        assert (again.format, values(again.sheets[0].tables[0])) == (kind, TABLE[1:])
        assert not book.warnings and not book.incomplete
    assert doctwill.load(path).metadata["format"] == kind


def test_excel_2003_xml_with_ampersands_that_stand_for_themselves(tmp_path):
    """Programs that put XML together forget to write ``&amp;``."""
    link = '<Cell ss:HRef="https://example.org/?a=1&b=2"><Data ss:Type="String">Merck & Co. &nbsp;&#53&#54</Data></Cell>'
    text = sheet_2003(cells("Name", "Count"), cells(link, 1), cells("R &amp; D", 2))
    with read(text) as book:
        assert book.warnings == ()
        (sheet,) = book.sheets
        assert values(sheet.tables[0]) == [("Merck & Co. \u00a0&#53&#54", 1), ("R & D", 2)]
        assert sheet.links == {"A2": "https://example.org/?a=1&b=2"}
    path = tmp_path / "a.xls"
    path.write_text(text)
    assert "R & D | 2" in doctwill.load(path).content


def test_excel_2003_xml_with_attributes_without_quotes():
    broken = "<Cell ss:StyleID=&#x27;s1&#x27;><Data ss:Type=String>a</Data></Cell>"
    hidden = "<Row ss:Hidden=1><Cell><Data ss:Type='String'>gone</Data></Cell></Row>"
    with read(
        sheet_2003(cells("Name", "Count"), cells(broken, 1), cells("b", 2)).replace(
            "</Table>", hidden + "</Table>"
        )
    ) as book:
        assert book.warnings == ()
        assert values(book.sheets[0].tables[0])[:2] == [("a", 1), ("b", 2)]
        assert book.sheets[0].hidden_rows == (4,)


def test_a_page_that_begins_with_words(tmp_path):
    """Programs write their notices or a title before the first tag."""
    text = (
        "Notice: a variable\n<table><tr><th>Name</th><th>Count</th></tr><tr><td>a</td><td>1</td></tr></table>"
    )
    table, rows = only(text)
    assert ([title.text for title in table.title_rows], rows) == (["Notice: a variable"], [("a", 1)])
    path = tmp_path / "a.xls"
    path.write_text(text)
    document = doctwill.load(path)
    assert document.metadata["format"] == "html" and "| a | 1 |" in document.content


def test_tables_of_one_row_that_follow_each_other_are_one():
    line = "<table><tr><td>{}</td><td>{}</td></tr></table>\n"
    form = "".join(line.format(*pair) for pair in (("Site", "A 1"), ("Lanes", "all"), ("Class", "any")))
    wide = "<table><tr><td>x</td><td>y</td><td>z</td></tr></table>"
    with read(form + wide + "<p>End</p>" + line.format("After", "words")) as book:
        tables = book.sheets[0].tables
        assert [column.name for column in tables[0].columns] == ["Site", "A 1"]
        assert values(tables[0]) == [("Lanes", "all"), ("Class", "any")]
    assert [[column.name for column in table.columns] for table in tables[1:]] == [
        ["x", "y", "z"],
        ["After", "words"],
    ]
    # The heads of a table that scrolls stand in a table of their own.
    heads = "<table><tr><th>Name</th><th>Count</th></tr></table>"
    body = "<table><tr><td>a</td><td>1</td></tr><tr><td>b</td><td>2</td></tr></table>"
    table, rows = only(heads + body)
    assert ([column.name for column in table.columns], rows) == (["Name", "Count"], [("a", 1), ("b", 2)])
    # Two tables of more rows stay two.
    with read(body.replace("a<", "Name<").replace(">1<", ">Count<") * 2) as book:
        assert len(book.sheets[0].tables) == 2


def test_the_numbers_of_a_page_tell_how_it_writes_them():
    page = "<table><tr><td>Name</td><td>Sum</td></tr><tr><td>a</td><td>{}</td></tr><tr><td>b</td><td>{}</td></tr></table>"
    for pair, found in [
        (("920.871", "1.003.473"), [920871, 1003473]),
        (("1.234,50", "-3,25"), [1234.5, -3.25]),
        (("1,234.50", "7,000"), [1234.5, 7000]),
        (("0.125", "7,000"), [0.125, 7000]),
        # A number below 1,000 beside it, or nothing that tells what the sign means
        (("7,000", "12"), [7000, 12]),
        (("7,000", "0"), ["7,000", "0"]),
        (("7.125", "12"), [7.125, 12]),
        # A column with a code stays text.
        (("00123", "12"), ["00123", "12"]),
    ]:
        _, rows = only(page.format(*pair))
        assert [row[1] for row in rows] == found, pair


@pytest.mark.parametrize("name", ["a.xls", "a.xlsx"])
def test_quotes_around_fields_of_a_workbook_that_is_text(name, tmp_path):
    """Excel takes them away. A file named .tsv keeps them, as the documentation says."""
    text = '"Name"\t"Count"\tSize\n"a, b"\t"1"\t5" pipe\n"c ""d"" e"\t"2"\t6"\n'
    path = tmp_path / name
    path.write_text(text)
    with read_workbook(path) as book:
        assert (book.format, values(book.sheets[0].tables[0])) == (
            "csv",
            [("a, b", 1, '5" pipe'), ('c "d" e', 2, '6"')],
        )
    document = doctwill.load(path)
    assert document.metadata["format"] == "csv"
    assert "| a, b | 1 |" in document.content and '"Name"' not in document.content
    with read(text, "a.tsv") as book:
        assert book.sheets[0].tables[0].columns[0].name == '"Name"'


@pytest.mark.parametrize("data, kind", [(HTML, "html"), (XML, "xml"), (TABS, "tsv"), (COMMAS, "csv")])
def test_a_workbook_without_a_name(data, kind):
    with read_workbook(io.BytesIO(data.encode())) as book:
        assert (book.format, values(book.sheets[0].tables[0])) == (kind, TABLE[1:])


@pytest.mark.parametrize("encoding", ["utf-8-sig", "utf-16", "utf-16-le", "cp1252", "utf-32"])
def test_a_page_and_xml_have_the_letters_of_their_encoding(encoding):
    declared = {"cp1252": "windows-1252"}.get(encoding, "utf-8" if encoding == "utf-8-sig" else "utf-16")
    text = page(grid(("Name", "Count"), ("Köln", "1"), ("Zürich", "2"))).replace("utf-8", declared)
    assert [line[0] for line in only(text.encode(encoding))[1]] == ["Köln", "Zürich"]
    text = sheet_2003(cells("Name", "Count"), cells("Köln", 1), cells("Zürich", 2))
    text = text.replace('"1.0"', f'"1.0" encoding="{declared}"')
    assert [line[0] for line in only(text.encode(encoding))[1]] == ["Köln", "Zürich"]


def test_text_with_the_name_of_a_text_file_is_text():
    """Only what is named .csv or .tsv is read as such, whatever it holds."""
    with read("<table><tr><td>a,b\n1,2\n", "a.csv") as book:
        assert (book.format, book.sheets[0].tables[0].columns[0].name) == ("csv", "<table><tr><td>a")


@pytest.mark.parametrize(
    "data, told",
    [
        (b"%PDF-1.4\n%\xe2\xe3\n1 0 obj\n<<>>\nendobj\n", "PDF"),
        (b"{\\rtf1 a}", "RTF"),
        (b'<?xml version="1.0"?><rss><channel/></rss>', "XML"),
        (b"\x89PNG\r\n\x1a\n" + bytes(40), None),
        (bytes(range(256)) * 4, None),
    ],
    ids=["pdf", "rtf", "rss", "png", "bytes"],
)
def test_what_is_no_workbook_is_refused(data, told):
    with pytest.raises(WorkbookError, match=told):
        read(data)


# --------------------------------------------------------------------------- damage and limits


OTHERS = {
    "a SYLK file": b'ID;PWXL;N;E\r\nP;PGeneral\r\nB;Y2;X2;D0 0 1 1\r\nF;Y1;X1\r\nC;K"Part"\r\nC;X2;K"Count"\r\nE\r\n',
    "a SYLK file ": b'ID;PPhp\nC;Y1;X1;K"Part"\nC;Y1;X2;K"Count"\nC;Y2;X1;K"Bolt"\nC;Y2;X2;K42\nE\n',
    "a DIF file": b'TABLE\r\n0,1\r\n"EXCEL"\r\nVECTORS\r\n0,1\r\n""\r\nDATA\r\n0,0\r\n""\r\n-1,0\r\nBOT\r\n0,42\r\nV\r\n-1,0\r\nEOD\r\n',
    "a Gnumeric workbook": gzip.compress(
        b'<?xml version="1.0"?>\n<gnm:Workbook xmlns:gnm="http://www.gnumeric.org/v10.dtd"></gnm:Workbook>'
    ),
}


@pytest.mark.parametrize("name", ["stock.xls", "stock.xlsx", None])
@pytest.mark.parametrize("kind", OTHERS)
def test_the_codes_of_other_spreadsheet_programs_are_no_values(kind, name):
    told = f"is {kind.strip()}, which DocTwill does not read.*libreoffice"
    with pytest.raises(InvalidWorkbookError, match=told):
        read_workbook(OTHERS[kind], filename=name)


def test_a_list_of_ids_and_prices_is_no_sylk_file():
    table, rows = only("ID;Preis;Menge\nA;2,50;4\nB;0,75;30\nC;Kabel;7\n")
    assert [column.name for column in table.columns] == ["ID", "Preis", "Menge"]
    assert [row[0] for row in rows] == ["A", "B", "C"]
    table, rows = only("TABLE,0\n0,1\n5,6\n")
    assert len(rows) >= 2


@pytest.mark.parametrize(
    "data",
    [
        sheet_2003(
            cells("Name", "Count"),
            cells("a", typed("DateTime", "2021-03-04T00:00:00", StyleID="day")),
            styles=STYLES,
        ),
        page(
            f"<h1>T</h1>{grid(('a', 'b'), ('<td x:num=1 rowspan=3>1</td>', '2'))}",
            "<style>.a{mso-number-format:0}</style>",
        ),
        archive(
            ("Book.htm", "html", book_page(("A", "s.htm", ""))), ("Book_files/s.htm", "html", HTML)
        ).decode(),
    ],
    ids=["xml", "html", "mhtml"],
)
def test_damaged_texts_end_in_a_table_or_an_error_of_the_reader(data):
    raw = data.encode()
    pieces = [raw[:at] for at in range(0, len(raw), 7)]
    pieces += [raw[:at] + b"\xff<" + raw[at + 2 :] for at in range(0, len(raw), 11)]
    pieces += [raw[:at] + raw[at + 9 :] for at in range(0, len(raw), 13)]
    for piece in pieces:
        try:
            with read(piece, include_formulas=True) as book:
                for sheet in book.sheets:
                    for table in sheet.tables:
                        list(table.iter_rows())
        except WorkbookError:
            pass


@pytest.mark.parametrize(
    "data, limit, size, name",
    [
        (page(grid(*[("a", "b")] * 40)), "max_cells", 60, "max_cells"),
        (sheet_2003(*[cells("a", 1)] * 40), "max_cells", 60, "max_cells"),
        (page(grid(*[("<td colspan=2>a</td>",)] * 40)), "max_merges", 30, "max_merges"),
        (sheets_2003(*[(f"S{n}", "", [cells("a")], "") for n in range(9)]), "max_sheets", 8, "max_sheets"),
        (
            page(grid(*[('<td><a href="http://a.b/">a</a></td>', "b")] * 40)),
            "max_annotations",
            30,
            "max_annotations",
        ),
        (page(grid(("a", "b")) + "<p>x</p>" * 40), "max_rows", 30, "max_rows"),
    ],
    ids=["cells", "cells of xml", "merges", "sheets", "links", "rows"],
)
def test_limits_have_their_names(data, limit, size, name):
    with pytest.raises(doctwill.workbook.model.WorkbookLimitError) as error:
        read(data, limits=doctwill.workbook.model.WorkbookLimits(**{limit: size}))
    assert error.value.args[0] == name or name in str(error.value)


@pytest.mark.parametrize(
    "data",
    [
        page("<table><tr>" + "<td colspan=16000 rowspan=60000>a</td>" * 50 + "</tr></table>"),
        page("<table>" * 400 + "<tr><td>a"),
        page("<div>" * 3000 + grid(("a", "b"), ("1", "2"))),
        page(grid(*[("<td rowspan=0 colspan=1000>a</td>",)] * 3000)),
        sheet_2003('<Column ss:Index="1" ss:Span="16383" ss:Hidden="1"/>' * 3000, cells("a")),
        sheet_2003(
            '<Row ss:Index="1048576"><Cell ss:Index="16384"><Data ss:Type="Number">1</Data></Cell></Row>'
        ),
        sheet_2003('<Row ss:Span="1048575" ss:Hidden="1"/>', cells("a")),
        sheet_2003(cells("a", '<Cell ss:MergeAcross="99999999999"><Data ss:Type="String">b</Data></Cell>')),
    ],
    ids=["spans", "tables", "depth", "tall", "columns", "corner", "hidden", "merge"],
)
def test_a_small_text_does_not_ask_for_much(data):
    began = dt.datetime.now()
    try:
        with read(data) as book:
            for sheet in book.sheets:
                for table in sheet.tables:
                    for _ in table.iter_rows():
                        pass
    except WorkbookError:
        pass
    assert dt.datetime.now() - began < dt.timedelta(seconds=20)
