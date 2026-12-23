"""The links on the cells of a worksheet keep their addresses in `load()` and `convert()`, as the links in the tables
of other files do. Passages, the words for a search, the names of columns and the values of cells have the words alone."""

import datetime
import struct
import time
import zipfile

import doctwill
import pytest
from test_opendocument import XLINK, package
from test_opendocument import load as opendocument

xlsxwriter = pytest.importorskip("xlsxwriter")
xlwt = pytest.importorskip("xlwt")

SITE = "https://example.org/"
NAMES = ["Part", "Price", "Since"]


def book(path, write):
    with xlsxwriter.Workbook(path) as workbook:
        sheet = workbook.add_worksheet("Parts")
        sheet.write_row("A1", NAMES)
        sheet.write_row("A2", ["Bolt", 3, 2019])
        sheet.write_row("A3", ["Nut", 4, 2020])
        write(sheet, workbook)
    return path


def test_every_way_out_of_a_workbook(tmp_path):
    def write(sheet, _):
        sheet.write_url("A2", SITE + "bolt?a=1&b=2", string="Bolt")
        sheet.write_url("A1", SITE + "parts", string="Part")

    path = book(tmp_path / "a.xlsx", write)
    doc = doctwill.load(path, include_table_cells=True)
    link = f"[Bolt]({SITE}bolt?a=1&b=2)"
    assert doc.content == (
        f"# Parts\n\n| [Part]({SITE}parts) | Price | Since |\n| --- | --- | --- |\n| {link} | 3 | 2019 |\n| Nut | 4 | 2020 |"
    )
    assert doc.tables[0]["headers"] == NAMES
    assert [cell["text"] for cell in doc.tables[0]["cells"]][:6] == [*NAMES, "Bolt", "3", "2019"]
    page = doctwill.convert(path, to="html")
    assert f'<a href="{SITE}bolt?a=1&amp;b=2" rel="noopener noreferrer nofollow">Bolt</a>' in page
    assert f'<link href="{SITE}bolt?a=1&amp;b=2">Bolt</link>' in doctwill.convert(path, to="xml")
    (item,) = doctwill.ingest([path])
    told = str([(chunk, chunk.units) for chunk in item.chunks]) + str(list(item.records()))
    assert "Bolt" in told and SITE not in told
    assert doctwill.read_workbook(path).sheets[0].links["A2"] == SITE + "bolt?a=1&b=2"


@pytest.mark.parametrize(
    ("write", "shown"),
    [
        # A place in the workbook, a file of the author and code lead nowhere outside.
        (lambda s: s.write_url("A2", "internal:'Parts'!A1", string="Bolt"), "Bolt"),
        (lambda s: s.write_url("A2", r"external:C:\Users\maria\bolt.xlsx", string="Bolt"), "Bolt"),
        (lambda s: s.write_url("A2", r"external:\\server\maria\bolt.xlsx", string="Bolt"), "Bolt"),
        # An address says nothing beside itself.
        (lambda s: s.write_url("A2", SITE + "bolt"), SITE + "bolt"),
        (lambda s: s.write_url("A2", SITE, string="see example.org, page 2"), "see example.org, page 2"),
        (lambda s: s.write_url("A2", "mailto:ann@example.org", string="ann@example.org"), "ann@example.org"),
        (
            lambda s: s.write_url("A2", "mailto:ann@example.org", string="Ann"),
            "[Ann](mailto:ann@example.org)",
        ),
        # Signs in the words and in the address
        (
            lambda s: s.write_url("A2", SITE + "a_(b)", string="a [1] | b"),
            rf"[a \[1\] \| b]({SITE}a_%28b%29)",
        ),
        # The first line alone, as no link goes over the end of a line
        (lambda s: s.write_url("A2", SITE, string="Bolt\nof steel"), f"[Bolt]({SITE})<br>of steel"),
        # Links that formulas make, where these name the address
        (lambda s: s.write_formula("A2", f'=HYPERLINK("{SITE}x","Bolt")', None, "Bolt"), f"[Bolt]({SITE}x)"),
        (lambda s: s.write_formula("A2", f'=HYPERLINK("{SITE}"&B1,"Bolt")', None, "Bolt"), "Bolt"),
    ],
)
def test_one_link(tmp_path, write, shown):
    path = book(tmp_path / "a.xlsx", lambda sheet, _: write(sheet))
    assert f"\n| {shown} | 3 | 2019 |\n" in doctwill.load(path).content


def test_the_kind_of_a_value_is_told_without_its_link(tmp_path):
    """The tables of a sheet are found by numbers and words. An address would make words of a number."""

    def write(sheet, workbook):
        date = workbook.add_format({"num_format": "yyyy-mm-dd"})
        for row in range(3, 9):
            sheet.write_url(row, 1, f"{SITE}{row}")
            sheet.write_number(row, 1, row)
            sheet.write_datetime(row, 2, datetime.date(2026, 1, row), date)
            sheet.write_string(row, 0, f"Pump {row}")

    path = book(tmp_path / "a.xlsx", write)
    doc = doctwill.load(path, include_table_cells=True)
    assert len(doc.tables) == 1 and doc.tables[0]["header_rows"] == [1]
    # An amount needs no address, and a table of statistics can have a link on each.
    assert "| Pump 5 | 5 | 2026-01-05 |" in doc.content and SITE not in doc.content


def test_a_link_over_an_area_and_on_merged_cells(tmp_path):
    def write(sheet, _):
        sheet.write_url("A2", SITE, string="Bolt")
        sheet.write_row("A4", ["Pin", 5, 2021])
        sheet.merge_range("A5:B5", "")
        sheet.write_url("A5", SITE + "all", string="All parts")
        sheet.write_number("C5", 7)

    made = book(tmp_path / "made.xlsx", write)
    path = tmp_path / "a.xlsx"
    with zipfile.ZipFile(made) as old, zipfile.ZipFile(path, "w") as new:
        for name in old.namelist():
            data = old.read(name).replace(b'<hyperlink ref="A2"', b'<hyperlink ref="A2:A3"')
            new.writestr(name, data.replace(b'<hyperlink ref="A5"', b'<hyperlink ref="A5:B5"'))
    text = doctwill.load(path).content
    for shown in (f"[Bolt]({SITE})", f"[Nut]({SITE})", f"[All parts]({SITE}all)"):
        assert text.count(shown) == 1, (shown, text)
    assert "<td>Pin</td>" in text


def test_the_page_of_a_table_with_links(tmp_path):
    """What a cell itself holds of Markdown stays a text on the page."""

    def write(sheet, _):
        sheet.write_url("A2", SITE + "bolt", string="Bolt *5* [x](y)")
        sheet.write_row("A4", ["[a](b) and *c*", "2 * 3 * 4", 2021])

    def merged(sheet, workbook):
        write(sheet, workbook)
        sheet.merge_range("A5:B5", "f[i](x)")
        sheet.write_number("C5", 7)

    for make in (write, merged):
        path = book(tmp_path / "a.xlsx", make)
        page = doctwill.convert(path, to="html")
        link = f'<a href="{SITE}bolt" rel="noopener noreferrer nofollow">Bolt *5* [x](y)</a>'
        assert f"<td>{link}</td>" in page, page
        assert "<td>[a](b) and *c*</td><td>2 * 3 * 4</td>" in page
        assert f"Bolt *5* [x](y) ({SITE}bolt)" in doctwill.convert(path, to="text")
    assert "f[i](x)" in page


def test_a_hidden_cell_keeps_its_link_to_itself(tmp_path):
    def write(sheet, _):
        sheet.write_url("A3", SITE + "secret", string="Nut")
        sheet.set_row(2, None, None, {"hidden": True})
        sheet.write_row("A4", ["Pin", 5, 2021])

    assert "secret" not in doctwill.load(book(tmp_path / "a.xlsx", write)).content


def hlink(row, column, address):
    """The record of a link (MS-XLS 2.4.140) with a URL moniker"""
    url = (address + "\0").encode("utf-16-le")
    head = struct.pack("<4H", row, row, column, column)
    link = bytes.fromhex("d0c9ea79f9bace118c8200aa004ba90b") + struct.pack("<II", 2, 3)
    return head + link + bytes.fromhex("e0c9ea79f9bace118c8200aa004ba90b") + struct.pack("<I", len(url)) + url


def old_book(path):
    workbook = xlwt.Workbook()
    sheet = workbook.add_sheet("Parts")
    for row, cells in enumerate([NAMES, ["Bolt", 3, 2019], ["Nut", 4, 2020]]):
        for column, value in enumerate(cells):
            sheet.write(row, column, value)
    records = [hlink(1, 0, SITE + "bolt"), hlink(2, 1, "file:///C:/Users/maria/a.xls")]
    data = b"".join(struct.pack("<HH", 0x01B8, len(record)) + record for record in records)
    # Behind the cells, before the end of the sheet
    written = sheet.get_biff_data
    sheet.get_biff_data = lambda: written()[:-4] + data + struct.pack("<HH", 0x000A, 0)
    workbook.save(str(path))
    return path


def test_an_old_workbook(tmp_path):
    lines = doctwill.load(old_book(tmp_path / "a.xls")).content.split("\n")
    assert f"| [Bolt]({SITE}bolt) | 3 | 2019 |" in lines and "| Nut | 4 | 2020 |" in lines


def test_an_opendocument_sheet():
    def link(words, address):
        return f'<text:a {XLINK} xlink:type="simple" xlink:href="{address}">{words}</text:a>'

    def cell(text, kind='office:value-type="string"'):
        return f"<table:table-cell {kind}>{text}</table:table-cell>"

    rows = [
        [f"<text:p>{link('Part', SITE + 'parts')}</text:p>", "<text:p>Price</text:p>"],
        [
            f"<text:p>see {link('Bo', SITE + 'bolt')}{link('lt', SITE + 'bolt')}</text:p><text:p>steel</text:p>",
            "<text:p>3</text:p>",
        ],
        ["<text:p>Nut</text:p>", f"<text:p>{link('4', SITE + '4')}</text:p>"],
    ]
    number = 'office:value-type="float" office:value="{}"'
    body = "".join(
        f"<table:table-row>{cell(a)}{cell(b, number.format(n + 2)) if n else cell(b)}</table:table-row>"
        for n, (a, b) in enumerate(rows)
    )
    doc = opendocument(
        "ods", f'<table:table table:name="Parts">{body}</table:table>', include_table_cells=True
    )
    assert doc.content.split("\n")[2:] == [
        f"| [Part]({SITE}parts) | Price |",
        "| --- | --- |",
        f"| see [Bolt]({SITE}bolt)<br>steel | 3 |",
        "| Nut | 4 |",
    ]
    assert doc.tables[0]["headers"] == ["Part", "Price"]
    assert [cell["text"] for cell in doc.tables[0]["cells"]][2:] == ["see Bolt\nsteel", "3", "Nut", "4"]


def open_book(path):
    link = f'<text:a {XLINK} xlink:type="simple" xlink:href="{SITE}bolt">Bolt</text:a>'
    texts = [["Part", "Price"], [link, "three"], ["Nut", "four"]]
    cells = "".join(
        "<table:table-row>"
        + "".join(
            f'<table:table-cell office:value-type="string"><text:p>{t}</text:p></table:table-cell>'
            for t in row
        )
        + "</table:table-row>"
        for row in texts
    )
    path.write_bytes(package("ods", f'<table:table table:name="Parts">{cells}</table:table>'))
    return path


@pytest.mark.parametrize("fmt", ["xlsx", "xls", "ods"])
def test_no_passage_has_an_address(tmp_path, fmt):
    """Whoever pays for embeddings by the word would pay for each of them."""
    make = {
        "xlsx": lambda path: book(path, lambda sheet, _: sheet.write_url("A2", SITE + "bolt", string="Bolt")),
        "xls": old_book,
        "ods": open_book,
    }[fmt]
    path = make(tmp_path / f"a.{fmt}")
    assert f"[Bolt]({SITE}bolt)" in doctwill.load(path).content
    read = [*doctwill.ingest([path]), *doctwill.ingest(path), *doctwill.ingest([path, path])]
    told = [str([dict(chunk), chunk.units]) for item in read for chunk in item.chunks]
    told += [str(list(item.records())) for item in read]
    told += [str(doctwill.convert(path, to="chunks")), str(list(doctwill.read_agent(path).chunks()))]
    told += [str([block.text for block in doctwill.read_layout(path).blocks])]
    assert len(told) >= 11
    for text in told:
        assert "Bolt" in text and "example.org" not in text, text[:400]


def test_many_links_take_no_longer_for_each(tmp_path):
    def seconds(count):
        def write(sheet, _):
            for row in range(3, 3 + count):
                sheet.write_url(row, 0, f"{SITE}{row}", string=f"Pump {row}")
                sheet.write_number(row, 1, row)

        path = book(tmp_path / f"{count}.xlsx", write)
        taken = []
        for _ in range(3):
            start = time.perf_counter()
            assert doctwill.load(path).content.count(SITE) == count
            taken.append(time.perf_counter() - start)
        return min(taken)

    seconds(100)
    assert seconds(32_000) < 20 * max(seconds(4_000), 0.02)
