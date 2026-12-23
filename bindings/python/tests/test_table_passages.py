"""Tables in `ingest` and `read_layout`: whole rows below what names them, and the rows that a passage cites."""

import pickle
import re
import zipfile

import doctwill
import pytest
from doctwill._native import count_tokens


def ingest(path, size=4096):
    (doc,) = doctwill.ingest(path, chunk_size=size)
    assert doc.status == "ok", doc.warnings
    return doc.chunks


def cell(text, kind="string", value=""):
    keys = f"office:value-type='{kind}'" + (f" office:value='{value}'" if value else "")
    return f"<table:table-cell {keys}><text:p>{text}</text:p></table:table-cell>"


def sheet(rows):
    row = "<table:table-row>{}</table:table-row>".format
    return "".join(
        row("".join(c if c.startswith("<") else cell(c) for c in r) or "<table:table-cell/>") for r in rows
    )


def save(path, rows):
    names = {"office": "office:1.0", "table": "table:1.0", "text": "text:1.0"}
    spaces = "".join(f" xmlns:{k}='urn:oasis:names:tc:opendocument:xmlns:{v}'" for k, v in names.items())
    body = f"<table:table table:name='Depot'>{rows}</table:table>"
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/vnd.oasis.opendocument.spreadsheet")
        z.writestr(
            "content.xml",
            f"<office:document-content{spaces}><office:body><office:spreadsheet>{body}"
            "</office:spreadsheet></office:body></office:document-content>",
        )
    return path


@pytest.fixture
def book(tmp_path):
    """An ODS file with a title over a blank row, and one table."""
    rows = [["Stock of pumps"], [], ["Part", "Place", "Units"]]
    rows += [[f"P-{n}", f"Shelf {n % 7}", f"{n * 3} pieces"] for n in range(60)]
    return save(tmp_path / "stock.ods", sheet(rows))


def test_each_passage_names_its_sheet_title_and_columns_and_cites_its_rows(book):
    chunks = ingest(book, 150)
    assert len(chunks) > 3
    row = 3
    for chunk in chunks:
        assert count_tokens(chunk["text"]) <= 150
        lead, title, names, rule, *rows = chunk["text"].split("\n")
        assert (lead, title) == ("# Depot", "Stock of pumps")
        assert names == "| Part | Place | Units |" and rule == "| --- | --- | --- |"
        source, (first, last) = chunk["evidence"][0], chunk["data"]["rows"]
        # The names stand in row 3 of the sheet, and only the first passage cites them.
        assert source["sheet"] == "Depot" and source["row"] == row
        shown = source["last_row"] - source["row"] + 1
        assert len(rows) == shown - (chunk is chunks[0]) and last - first + 1 == shown
        assert rows[-1].startswith(f"| P-{source['last_row'] - 4} |")
        row = source["last_row"] + 1
    assert row == 64
    # The title is cited where it is shown first, and has no passage of its own.
    assert len(chunks[0]["evidence"]) == 2 and len(chunks[1]["evidence"]) == 1
    (whole,) = ingest(book)
    assert whole["text"].count("Stock of pumps") == 1 and whole["data"]["rows"] == [1, 61]


def test_captions_stand_with_the_rows(tmp_path):
    path = tmp_path / "report.html"
    rows = "".join(f"<tr><td>Town {n}</td><td>{n}.5</td></tr>" for n in range(30))
    for caption, own in (("Table 3. Rain", 0), ("Rain in the towns of the north. " * 8, 1)):
        path.write_text(
            f"<p>Intro</p><table><caption>{caption}</caption><tr><th>Town</th><th>mm</th></tr>{rows}</table>"
        )
        chunks = ingest(path, 130)
        tables = [c for c in chunks if c["kind"] == "table"]
        first = chunks.index(tables[0])
        assert tables == chunks[first:] and len(tables) > 2
        assert all(c["text"].startswith(caption[:13]) and "| Town | mm |" in c["text"] for c in tables)
        assert "\n".join(c["text"] for c in chunks).count("Town 17") == 1
        # A long caption is shown once as it is, right before the rows, which repeat its start. Standing
        # alone it is a short passage, so it joins the paragraph above it; it never joins the rows.
        shown = [c for c in chunks[:first] if caption.strip() in c["text"]]
        assert len(shown) == own and (not own or chunks[first - 1]["text"].endswith(caption.strip()))


def test_merged_cells_take_only_the_room_that_is_left(tmp_path):
    path = tmp_path / "wide.html"
    rows = "".join(
        f"<tr><td rowspan=2>Site {n}</td>{'<td>1</td>' * 9}</tr><tr>{'<td>2</td>' * 9}</tr>"
        for n in range(40)
    )
    path.write_text(f"<table><tr><th>Site</th>{'<th>kg</th>' * 9}</tr>{rows}</table>")
    for room, fits in ((9000, True), (2400, False)):
        doc = doctwill.read_agent(path)
        chunks = list(doc.chunks(room, max_text_size=700, measure=count_tokens, graph_aided=True))
        assert len(chunks) > 2 and all(("cells" in c["data"]) == fits for c in chunks[:-1])
        assert all(not c["limitations"] and "context_omitted" not in c for c in chunks)
        assert all("index_text" in c for c in chunks)
    (small, *_) = ingest(path, 60)
    first, last = small["data"]["rows"]
    assert {c["row"] for c in small["data"]["cells"]} == set(range(first, last + 1))
    assert all("| Site 7 |" in c["text"] for c in chunks if 17 in range(*c["data"]["rows"]))


def test_the_cells_of_a_packet_have_the_values_behind_their_texts(tmp_path):
    rows = [
        ["Part", "Share"],
        ["Pump", cell("12.3%", "percentage", "0.12345")],
        ["Valve", cell("0.4", "float", "0.4")],
    ]
    (packet,) = ingest(save(tmp_path / "share.ods", sheet(rows)))
    cells = {(c["row"], c["column"]): (c["text"], c.get("value")) for c in packet["data"]["cells"]}
    assert cells[2, 2] == ("12.3%", "0.12345") and cells[3, 2] == ("0.4", None)
    assert "| Pump | 12.3% |" in packet["text"]
    assert "0.12345" not in packet["text"] + packet["index_text"] + str(packet.layers)


def test_any_measure_bounds_the_passages(book):
    graph = doctwill.read_layout(book)
    for size in (30, 90, 400):
        for measure in (len, lambda text: len(text.encode()), count_tokens):
            chunks = graph.chunks(size, measure=measure)
            assert all(measure(c.text) <= size for c in chunks)
            text = "\n".join(c.text for c in chunks)
            assert all(f"P-{n}" in text and f"{n * 3} pieces" in text for n in range(60))

    def broken(text):
        raise RuntimeError("no measure")

    with pytest.raises(RuntimeError, match="no measure"):
        graph.chunks(400, measure=broken)
    # The graph can go to another process, where it has no native document.
    copy = pickle.loads(pickle.dumps(graph))
    assert copy.to_dict() == graph.to_dict()
    assert all("| Part | Place | Units |" in c.text for c in copy.chunks(400) if "P-3" in c.text)


def _yard(path, rows, line=None, size=600):
    """A page with a heading, a line if there is one, and a table, whose first row names its columns."""
    if path.suffix == ".html":
        cells = [
            "".join(f"<{'td' if n else 'th'}>{cell}</{'td' if n else 'th'}>" for cell in row)
            for n, row in enumerate(rows)
        ]
        table = "".join(f"<tr>{row}</tr>" for row in cells)
        path.write_text(
            f"<h1>Stock of the harbour</h1>{f'<p>{line}</p>' if line else ''}<table>{table}</table>"
        )
    elif path.suffix == ".md":
        first, *others = (f"| {' | '.join(row)} |" for row in rows)
        table = "\n".join([first, "| --- " * len(rows[0]) + "|", *others])
        path.write_text(f"# Stock of the harbour\n\n{f'{line}{chr(10) * 2}' if line else ''}{table}\n")
    else:
        file = pytest.importorskip("docx").Document()
        file.add_heading("Stock of the harbour", 1)
        if line:
            file.add_paragraph(line)
        table = file.add_table(len(rows), len(rows[0]))
        for n, row in enumerate(rows):
            for cell, text in zip(table.rows[n].cells, row, strict=True):
                cell.text = text
                cell.paragraphs[0].runs[0].bold = not n
        file.save(path)
    (item,) = doctwill.ingest(path, chunk_size=size)
    return [packet["text"] for packet in item.chunks]


@pytest.mark.parametrize("ending", [".html", ".md", ".docx"])
@pytest.mark.parametrize("line", [None, "Counted in spring"])
def test_a_long_first_row_leaves_no_passage_without_its_heading_or_with_names_alone(tmp_path, ending, line):
    for count in range(100, 420, 9):
        oaks = [f"oak{n}" for n in range(count)]
        rows = [("Goods", "Yard"), ("Timber", " ".join(oaks)), ("Peat", "Borve"), ("Salt", "Ness")]
        texts = _yard(tmp_path / f"{count}{ending}", rows, line)
        for text in texts:
            assert text.startswith("# Stock of the harbour\n"), (count, text[:80])
            assert not text.rstrip().endswith("--- |"), (count, text)
        assert re.findall(r"oak\d+", "\n".join(texts)) == oaks


def test_a_row_that_is_a_little_longer_than_a_passage_fills_it(tmp_path):
    for count in range(1692, 1704, 3):
        rows = [("Goods", "Yard"), ("Timber", " ".join(f"oak{n}" for n in range(count)))]
        first, second = _yard(tmp_path / f"{count}.md", rows, "Counted in spring", size=4096)
        assert count_tokens(first) > 3500 and "oak" in second, (
            count,
            count_tokens(first),
            count_tokens(second),
        )


@pytest.mark.parametrize("ending", [".html", ".md", ".docx"])
def test_each_part_of_a_large_table_has_the_heading_and_the_line_above_it(tmp_path, ending):
    rows = [("Goods", "Yard"), *((f"Load {n}", f"Yard {n * 7}") for n in range(200))]
    texts = _yard(tmp_path / f"a{ending}", rows, "Counted in spring")
    assert len(texts) > 2
    for text in texts:
        assert text.startswith("# Stock of the harbour\nCounted in spring\n| Goods | Yard |\n"), text[:90]


@pytest.mark.parametrize("ending", [".html", ".docx"])
def test_each_part_of_a_long_text_in_a_table_without_names_has_its_heading(tmp_path, ending):
    oaks = [f"oak{n}" for n in range(900)]
    path = tmp_path / f"a{ending}"
    if ending == ".html":
        path.write_text(f"<h1>Stock of the harbour</h1><table><tr><td>{' '.join(oaks)}</td></tr></table>")
        (item,) = doctwill.ingest(path, chunk_size=600)
        texts = [packet["text"] for packet in item.chunks]
    else:
        texts = _yard(path, [(" ".join(oaks),)])
    assert len(texts) > 2 and all(text.startswith("# Stock of the harbour\n") for text in texts), [
        t[:60] for t in texts
    ]
    assert re.findall(r"oak\d+", "\n".join(texts)) == oaks


def test_only_the_first_part_of_a_long_row_cites_what_stands_above_it(tmp_path):
    path = tmp_path / "a.md"
    _yard(path, [("Goods", "Yard"), ("Timber", " ".join(f"oak{n}" for n in range(900)))], "Counted in spring")
    (item,) = doctwill.ingest(path, chunk_size=600)
    assert len(item.chunks) > 3
    assert [packet["data"]["rows"] for packet in item.chunks] == [[1, 2]] + [[2, 2]] * (len(item.chunks) - 1)
    # The line above the table is a block of its own.
    assert [len(packet["evidence"]) for packet in item.chunks] == [2] + [1] * (len(item.chunks) - 1)
