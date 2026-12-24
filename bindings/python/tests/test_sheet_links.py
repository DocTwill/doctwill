"""The links on the cells of a worksheet keep their addresses in `load()` and `convert()`, as the links in the tables
of other files do. Passages, the words for a search, the names of columns and the values of cells have the words alone."""

import datetime
import io
import json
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
    assert item.metadata["links"] == doc.metadata["links"]
    assert {link["cell"]: link["address"] for link in item.metadata["links"]} == {
        "A1": SITE + "parts",
        "A2": SITE + "bolt?a=1&b=2",
    }
    assert json.loads(doctwill.convert(path, to="json"))["metadata"]["links"] == item.metadata["links"]
    assert [link for chunk in item.chunks for link in chunk.get("links", ())] == item.metadata["links"]
    assert "Bolt" in item.chunks[0]["text"] and SITE not in item.chunks[0]["text"]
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

    path = book(tmp_path / "a.xlsx", write)
    doc = doctwill.load(path)
    assert "secret" not in doc.content
    assert "links" not in doc.metadata
    (item,) = doctwill.ingest(path)
    assert "links" not in item.metadata and "secret" not in str(item.chunks)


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
    (destination,) = doctwill.load(path).metadata["links"]
    assert (destination["sheet"], destination["cell"], destination["address"], destination["text"]) == (
        "Parts",
        "A2",
        SITE + "bolt",
        "Bolt",
    )
    for item in read:
        assert item.metadata["links"] == [destination]
        assert [v for packet in item.chunks for v in packet.get("links", ())] == [destination]
    chunks = doctwill.convert(path, to="chunks")
    assert chunks.links == [destination]
    assert [v for chunk in chunks for v in chunk["packet"].get("links", ())] == [destination]
    # The packet includes the destination. Only the label goes into the index and excerpts.
    told = [str([chunk["text"], chunk.units, chunk.layers]) for item in read for chunk in item.chunks]
    told += [str([text for text, _ in item.records()]) for item in read]
    told += [str([(c["text"], c["embed"]) for c in chunks]), str(list(doctwill.read_agent(path).chunks()))]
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


@pytest.mark.parametrize("macro", [False, True])
def test_addresses_follow_cells_across_splits_and_sheets(tmp_path, macro):
    from test_macro_passages import project

    p = tmp_path / ("manual.xlsm" if macro else "manual.xlsx")
    with xlsxwriter.Workbook(p) as wb:
        if macro:
            wb.add_vba_project(io.BytesIO(project("Sub Go()\r\nEnd Sub")), is_stream=True)
        for name in ("Parts", "Repairs", "Private"):
            sheet = wb.add_worksheet(name)
            sheet.write_row(0, 0, ["Item", "Zone", "Manual", "Picture"])
            for row in range(1, 25):
                sheet.write_row(row, 0, [f"Valve {row}", "North"])
                sheet.write_url(row, 2, f"{SITE}{name}/{row}", string="Open")
                sheet.write_url(row, 3, f"{SITE}LEAK/{row}", string="Private")
            sheet.set_column("D:D", None, None, {"hidden": True})
            sheet.set_row(5, None, None, {"hidden": True})
            if name == "Private":
                sheet.hide()
    doc = doctwill.load(p)
    expected = [
        {"sheet": name, "cell": f"C{row + 1}", "text": "Open", "address": f"{SITE}{name}/{row}"}
        for name in ("Parts", "Repairs")
        for row in range(1, 25)
        if row != 5
    ]
    assert doc.metadata["links"] == expected
    for size in (8, 64, 4096):
        (item,) = doctwill.ingest(p, chunk_size=size)
        assert item.metadata["links"] == expected
        found = set()
        for index, packet in item.records():
            cells = packet.get("data", {}).get("cells", [])
            for ref in packet.get("links", []):
                assert ref["sheet"] == packet["data"]["sheet"]
                assert ref["cell"] in {c["cell"] for c in cells}
                found.add(ref["address"])
            assert SITE not in str((index, packet.units, packet["text"]))
        assert found == {r["address"] for r in expected}
        assert "LEAK" not in str(item.chunks)


def test_linked_numeric_cells_and_static_formulas_have_evidence(tmp_path):
    def write(sheet, _):
        sheet.write_url("B2", SITE + "quantity", string="3")
        sheet.write_number("B2", 3)
        sheet.write_formula("A3", f'=HYPERLINK("{SITE}catalog?a=1&b=2","Nut")', None, "Nut")
        sheet.write_formula("A4", f'=HYPERLINK("{SITE}"&A1,"Part")', None, "Part")
        sheet.write_url("A5", "internal:Parts!A1", string="Local")
        sheet.write_url("A6", r"external:C:\Users\private\parts.xlsx", string="On disk")

    p = book(tmp_path / "links.xlsx", write)
    doc = doctwill.load(p)
    (item,) = doctwill.ingest(p)
    assert (
        item.metadata["links"]
        == doc.metadata["links"]
        == [
            {"sheet": "Parts", "cell": "B2", "text": "3", "address": SITE + "quantity"},
            {"sheet": "Parts", "cell": "A3", "text": "Nut", "address": SITE + "catalog?a=1&b=2"},
        ]
    )


def test_dense_links_respect_the_evidence_budget(tmp_path):
    from doctwill._native import count_tokens

    def write(sheet, _):
        for r in range(1, 100):
            sheet.write_url(r, 0, SITE + f"{r}/" + "abc-0123456789" * 96, string=f"Parts {r}")
            sheet.write_number(r, 1, r)

    p = book(tmp_path / "dense.xlsx", write)
    (item,) = doctwill.ingest(p, chunk_size=384)
    assert len(item.metadata["links"]) == 99
    found = set()
    for text, packet in item.records():
        assert count_tokens(json.dumps(packet, ensure_ascii=False, separators=(",", ":"))) <= 4096
        assert count_tokens(text) <= 384 and SITE not in text
        found.update(link["cell"] for link in packet.get("links", ()))
        found.update(item.metadata["links"][n]["cell"] for n in packet.get("link_refs", ()))
    assert found == {f"A{n}" for n in range(2, 101)}
    chunks = doctwill.convert(p, to="chunks", size=384)
    assert chunks.links == item.metadata["links"]
    assert any(c["packet"].get("link_refs") for c in chunks)


def test_links_are_limited_and_stop_at_the_visible_frontier(tmp_path):
    def write(sheet, _):
        for r in range(1, 51):
            sheet.write_url(r, 0, SITE + str(r), string=f"Pump {r}")
            sheet.write_number(r, 1, 100 + r)

    p = book(tmp_path / "limited.xlsx", write)
    for doc in [doctwill.load(p, max_cells=12), *doctwill.ingest(p, limits={"max_cells": 12})]:
        links = doc.metadata["links"]
        assert links and len({v["cell"] for v in links}) == len(links)
        assert all(int(v["cell"][1:]) <= 5 for v in links)
    for doc in [doctwill.load(p, max_blocks=4), *doctwill.ingest(p, limits={"max_blocks": 4})]:
        assert len(doc.metadata.get("links", [])) <= 4
        if doc.metadata.get("links_truncated"):
            assert any("worksheet links" in note for note in doc.warnings)


def test_legacy_caption_and_columns_follow_their_own_citations(tmp_path):
    # A small table can become a caption to the larger one. The column after
    # the hidden one has a different position in the table and on the sheet.
    path = tmp_path / "catalog.xls"
    book = xlwt.Workbook()
    sheet = book.add_sheet("Catalog")
    sheet.write(2, 1, "Winter parts catalog")
    sheet.col(3).hidden = True
    records = [hlink(2, 1, SITE + "winter")]
    for row in range(1, 11):
        for col in range(1, 17):
            label = f"Header {col}" if row == 1 else f"Visit {row}/{col}"
            sheet.write(5 + row, col, label)
            if row > 1 and (col % 4 == 0 or col == 3):
                records.append(hlink(5 + row, col, SITE + f"row{row}col{col}"))
    data = b"".join(struct.pack("<HH", 0x01B8, len(record)) + record for record in records)
    written = sheet.get_biff_data
    sheet.get_biff_data = lambda: written()[:-4] + data + struct.pack("<HH", 0x000A, 0)
    book.save(str(path))
    expected = doctwill.load(path).metadata["links"]
    assert expected[0]["cell"] == "B3" and expected[0]["address"] == SITE + "winter"
    assert len(expected) == 37 and all(ref["column"] == 1 or ref["column"] % 4 == 3 for ref in expected)
    for size in (24, 96, 4096):
        (result,) = doctwill.ingest(path, chunk_size=size)
        assert result.metadata["links"] == expected
        seen = set()
        for packet in result.chunks:
            for link in packet.get("links", ()):
                assert link["text"] in packet["text"]
                seen.add(link["cell"])
        assert seen == {entry["cell"] for entry in expected}


def test_addresses_from_ods_use_only_the_shown_runs(tmp_path):
    def cell(text):
        return f'<table:table-cell office:value-type="string"><text:p>{text}</text:p></table:table-cell>'

    def link(text, address):
        return f'<text:a {XLINK} xlink:type="simple" xlink:href="{address}">{text}</text:a>'

    row = "<table:table-row>{}</table:table-row>"
    body = row.format(cell("Name") + cell("Other"))
    body += row.format(
        cell(
            "See "
            + link("Bo", SITE + "bolt")
            + link("lt", SITE + "bolt")
            + " and "
            + link("Nut", SITE + "nut")
        )
        + cell("[Made up](https://example.org/forged)")
    )
    body += row.format(cell(link("Local", "file:///private/data")) + cell(link("Here", "#anchor")))
    body += row.replace("<table:table-row>", '<table:table-row table:visibility="collapse">').format(
        cell(link("Hidden", SITE + "LEAK")) + cell("hidden row")
    )
    path = tmp_path / "references.ods"
    path.write_bytes(package("ods", f'<table:table table:name="Reading">{body}</table:table>'))
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    assert item.metadata["links"] == doc.metadata["links"]
    assert [(v["cell"], v["text"], v["address"]) for v in doc.metadata["links"]] == [
        ("A2", "Bolt", SITE + "bolt"),
        ("A2", "Nut", SITE + "nut"),
    ]
    assert len([e for c in item.chunks for e in c.get("links", ())]) == 2


def test_external_relation_type_and_attribute_whitespace(tmp_path):
    def write(sheet, _):
        sheet.write_url("A2", SITE + "bolt", string="Bolt")
        sheet.write_url("A3", SITE + "wrong", string="Nut")

    original = book(tmp_path / "original.xlsx", write)
    path = tmp_path / "types.xlsx"
    with zipfile.ZipFile(original) as old, zipfile.ZipFile(path, "w") as new:
        for name in old.namelist():
            data = old.read(name).replace(b"<hyperlink ", b"<hyperlink\n ")
            if name.endswith("sheet1.xml.rels"):
                data = data.replace(
                    b'/hyperlink" Target="https://example.org/wrong"',
                    b'/image" Target="https://example.org/wrong"',
                )
                assert b'/image"' in data
            new.writestr(name, data)
    loaded = doctwill.load(path)
    assert SITE + "bolt" in loaded.content and SITE + "wrong" not in loaded.content
    (item,) = doctwill.ingest(path)
    assert (
        item.metadata["links"]
        == loaded.metadata["links"]
        == [{"sheet": "Parts", "cell": "A2", "text": "Bolt", "address": SITE + "bolt"}]
    )
    packet = next(c for c in item.chunks if c.get("links"))
    packet["links"][0]["text"] = "Changed"
    assert item.metadata["links"][0]["text"] == "Bolt"


def test_sparse_links_give_the_same_packets_as_a_full_json_check(tmp_path, monkeypatch):
    import doctwill._sheet_links as linking
    from doctwill._native import _TokenCounter, count_tokens

    def write(sheet, _):
        for r in range(4, 800):
            sheet.write_row(r, 0, [f"Item {r}", r, 2024])
            if r % 13 == 0:
                sheet.write_url(r, 0, SITE + str(r), string=f"Item {r}")

    path = book(tmp_path / "sampling.xlsx", write)
    active = []

    class Exact:
        def cell_bound(self, cells):
            active.append(len(cells))

        def fits_json(self, packet, budget):
            return _TokenCounter().fits_json(packet, budget)

    for size in (128, 1024, 3072, 4096):
        (optimized,) = doctwill.ingest(path, chunk_size=size)
        with monkeypatch.context() as patch:
            patch.setattr(linking, "_TokenCounter", Exact)
            (control,) = doctwill.ingest(path, chunk_size=size)
        assert optimized.chunks == control.chunks
        for packet in optimized.chunks:
            encoded = json.dumps(packet, separators=(",", ":"), ensure_ascii=False)
            assert count_tokens(encoded) <= max(size * 8, 4096)
    assert active


def linked_grid(path, rows):
    workbook = xlwt.Workbook()
    sheet = workbook.add_sheet("Survey")
    records = []
    for i, row in enumerate(rows):
        for j, value in enumerate(row):
            sheet.write(i, j, value)
            records.append(hlink(i, j, f"{SITE}{i}/{j}"))
    data = b"".join(struct.pack("<HH", 0x01B8, len(record)) + record for record in records)
    written = sheet.get_biff_data
    sheet.get_biff_data = lambda: written()[:-4] + data + struct.pack("<HH", 0x000A, 0)
    workbook.save(str(path))
    return path


@pytest.mark.parametrize("label", [" Parts catalog ", "R&D\nStation", "A | B", " Costs   and\n  benefits "])
def test_a_caption_link_survives_the_whitespace_of_the_passage(tmp_path, label):
    path = linked_grid(tmp_path / "title.xls", [[label], [], ["Status"]])
    (doc,) = doctwill.ingest(path)
    assert {entry["cell"] for p in doc.chunks for entry in p.get("links", [])} == {"A1", "A3"}
    assert doc.metadata["links"][0]["text"] == label


@pytest.mark.parametrize(("width", "size"), [(16, 192), (48, 512), (60, 4096), (20, 96)])
def test_a_group_of_headings_alone_does_not_shorten_the_cited_rows(tmp_path, width, size):
    head = [f"Field {n}" for n in range(1, width + 1)]
    body = ["Survey 1", *[f"Item 1-{n}" for n in range(2, width // 2 + 1)]]
    path = linked_grid(tmp_path / "columns.xls", [head, body])
    (doc,) = doctwill.ingest(path, chunk_size=size)
    links = doc.metadata["links"]
    assert len(links) == len(head) + len(body)
    seen = set()
    for p in doc.chunks:
        if "Survey 1" in p["text"]:
            assert p["data"]["rows"][-1] == p["evidence"][0]["last_row"] == 2
        items = [*p.get("links", ()), *(links[n] for n in p.get("link_refs", ()))]
        for link in items:
            assert link["text"] in p["text"].split(" | ") or f"| {link['text']} |" in p["text"]
            seen.add(link["cell"])
    assert seen == {link["cell"] for link in links}
    assert [c["packet"] for c in doctwill.convert(path, to="chunks", size=size)] == doc.chunks


def test_a_column_group_cites_only_rows_it_shows_even_when_labels_repeat(tmp_path):
    # The east row stops after the first measurement. A later group can
    # have the header and west row, but no east row between them.
    head = ["Place", "Code", *[f"Day {n}" for n in range(1, 41)]]
    body = [["Depot", "East site", "First"], ["Depot", "West site", *[f"West{n}" for n in range(1, 41)]]]
    path = linked_grid(tmp_path / "stations.xls", [head, *body])
    (doc,) = doctwill.ingest(path, chunk_size=128)
    checked = 0
    for p in doc.chunks:
        if "West site" in p["text"] and "East site" not in p["text"]:
            checked += 1
            found = [*p.get("links", ()), *(doc.metadata["links"][i] for i in p.get("link_refs", ()))]
            assert "A3" in {link["cell"] for link in found}
            assert all(link["row"] != 2 for link in found)
            assert all(c["row"] != 2 for c in p["data"].get("cells", []))
    assert checked
