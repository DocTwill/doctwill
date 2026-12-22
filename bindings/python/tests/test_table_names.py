"""Tables of Word and PDF files in `ingest()`: every part of a table names its columns, and no row of data does."""

import re

import doctwill
import pytest
from doctwill._native import count_tokens
from test_pdf_table_names import canvas, grid, write

ADDRESS = re.compile(r"R\d+C\d+(?::R\d+C\d+)?=")
# A header of two rows, whose years are cells over two columns each, and a region over five rows of depots.
HEAD = [["Region", "Depot", "2024", "", "2025", ""], ["", "", "Net", "Gross", "Net", "Gross"]]
HEAD_SPANS = [((0, 0), (0, 1)), ((1, 0), (1, 1)), ((2, 0), (3, 0)), ((4, 0), (5, 0))]
NAMES = "| Region | Depot | 2024 / Net | 2024 / Gross | 2025 / Net | 2025 / Gross |"
REGIONS = ["Alder", "Birch", "Cedar", "Dogwood", "Elder"]


def depots():
    """The rows of 25 depots, the first cell only in the first row of its region, and the merged cells of all rows."""
    rows, spans = [], list(HEAD_SPANS)
    for r, region in enumerate(REGIONS):
        spans.append(((0, 2 + 5 * r), (0, 6 + 5 * r)))
        for n in range(5):
            number = 5 * r + n + 1
            values = [f"{number}{k}7" for k in range(1, 5)]
            rows.append([region if n == 0 else "", f"Depot {number:02}", *values])
    return HEAD + rows, spans


def word(path, *parts):
    """A Word file of paragraphs, given as a text or (text, style), and tables, given as (rows, merged cells)."""
    docx = pytest.importorskip("docx")
    document = docx.Document()
    for part in parts:
        if isinstance(part, str):
            document.add_paragraph(part)
        elif isinstance(part[1], str):
            document.add_paragraph(part[0], style=part[1])
        else:
            rows, spans = part
            table = document.add_table(rows=len(rows), cols=len(rows[0]))
            for (left, top), (right, bottom) in spans:
                table.cell(top, left).merge(table.cell(bottom, right))
            for r, row in enumerate(rows):
                for c, text in enumerate(row):
                    if text:
                        table.cell(r, c).text = text
    document.save(path)
    return path


def tables(path, size):
    (item,) = doctwill.ingest(path, chunk_size=size)
    return [packet for packet in item.chunks if packet["kind"] == "table"]


def pdf(path, rows, spans, header):
    page = canvas(path)
    write(page, 60, 40, ["Coal in the depots"], "Helvetica-Bold", 14)
    write(page, 60, 70, ["All amounts are given in tonnes and were counted by hand."])
    grid(page, rows, 60, 100, [80, 90, 70, 70, 70, 70], header=header, spans=spans)
    page.showPage()
    page.save()
    return path


@pytest.mark.parametrize("kind", ["docx", "pdf"])
def test_every_part_of_a_merged_table_names_its_columns(tmp_path, kind):
    rows, spans = depots()
    if kind == "docx":
        path = word(tmp_path / "depots.docx", ("Coal in the depots", "Heading 1"), (rows, spans))
    else:
        path = pdf(tmp_path / "depots.pdf", rows, spans, 2)
    packets = tables(path, 160)
    assert len(packets) > 2
    seen = []
    for packet in packets:
        assert count_tokens(packet["text"]) <= 160 and not ADDRESS.search(packet["text"])
        lines = packet["text"].split("\n")
        assert "Coal in the depots" in lines[0]
        at = lines.index(NAMES)
        assert lines[at + 1] == "| --- | --- | --- | --- | --- | --- |"
        for line in lines[at + 2 :]:
            region, depot, *values = line.strip("| ").split(" | ")
            number = int(depot.removeprefix("Depot "))
            # The cell over five rows names each of them.
            assert region == REGIONS[(number - 1) // 5]
            assert values == [f"{number}{k}7" for k in range(1, 5)]
            seen.append(number)
        for unit in packet.units:
            assert "2024 / Net" in unit["text"] and NAMES in unit["excerpt"]
    assert seen == list(range(1, 26))
    # The place and the size of each cell stay beside the text.
    cells = {(c["row"], c["column"]): c for p in packets for c in p["data"]["cells"]}
    assert cells[1, 3]["text"] == "2024" and cells[1, 3]["colspan"] == 2
    assert cells[3, 1]["text"] == "Alder" and cells[3, 1]["rowspan"] == 5
    first, last = packets[-1]["data"]["rows"]
    assert packets[-1]["data"]["shape"] == [27, 6] and first > 3 and last == 27


def test_a_plain_table_repeats_all_rows_of_its_names(tmp_path):
    head = [["", "Winter", "", "Summer", ""], ["Depot", "Coal", "Gas", "Coal", "Gas"]]
    rows = [[f"Depot {n:02}", *(f"{n}{k}7" for k in range(1, 5))] for n in range(1, 31)]
    path = word(tmp_path / "plain.docx", (head + rows, []))
    assert doctwill.load(path).tables[0]["header_rows"] == [1, 2]
    packets = tables(path, 160)
    assert len(packets) > 2
    for packet in packets:
        assert packet["text"].startswith(
            "| Depot | Winter / Coal | Winter / Gas | Summer / Coal | Summer / Gas |\n| ---"
        )
    assert re.findall(r"Depot (\d\d)", "\n".join(p["text"] for p in packets)) == [
        f"{n:02}" for n in range(1, 31)
    ]


def write_rows(path, rows):
    """A table without anything around it, in the format that the path names. A row of one text is as wide as the table."""
    kind, wide = path.suffix[1:], max(map(len, rows))
    if kind == "docx":
        spans = [((0, r), (wide - 1, r)) for r, row in enumerate(rows) if len(row) == 1]
        return word(path, ([row + [""] * (wide - len(row)) for row in rows], spans))
    if kind == "pptx":
        pptx = pytest.importorskip("pptx")
        show = pptx.Presentation()
        slide = show.slides.add_slide(show.slide_layouts[6])
        table = slide.shapes.add_table(len(rows), wide, 0, 0, 5_000_000, 3_000_000).table
        for r, row in enumerate(rows):
            for c, text in enumerate(row):
                table.cell(r, c).text = text
            if len(row) == 1:
                table.cell(r, 0).merge(table.cell(r, wide - 1))
        show.save(path)
    elif kind == "csv":
        path.write_text("\n".join(",".join(f'"{text}"' for text in row) for row in rows))
    elif kind == "html":
        cells = [
            [f"<td{f' colspan={wide}' if len(row) == 1 else ''}>{text}</td>" for text in row] for row in rows
        ]
        path.write_text(f"<table>{''.join(f'<tr>{chr(10).join(row)}</tr>' for row in cells)}</table>")
    else:
        edges = {1: "\\cellx8000", wide: "".join(f"\\cellx{8000 * (c + 1) // wide}" for c in range(wide))}
        lines = [
            f"\\trowd{edges[len(row)]}{''.join(f' {text}{chr(92)}cell' for text in row)}\\row" for row in rows
        ]
        path.write_text("{\\rtf1\\ansi" + "\n".join(lines) + "\\pard}")
    return path


def terms(first, last):
    """Entries of a list of terms. Nothing in it names its columns."""
    text = "The board of the term {:02} meets in the town hall, and all of its notes are open to read."
    return [[f"Term {n:02}", text.format(n)] for n in range(first, last)]


FORMATS = ["docx", "pptx", "html", "csv", "rtf"]


@pytest.mark.parametrize("size", [160, 4096])
@pytest.mark.parametrize("kind", FORMATS)
def test_no_row_of_data_stands_for_the_names(tmp_path, kind, size):
    """The first row of a list is an entry like all others and stands once."""
    path = write_rows(tmp_path / f"terms.{kind}", terms(0, 24))
    assert doctwill.load(path).tables[0]["header_rows"] == []
    packets = tables(path, size)
    text = "\n".join(p["text"] for p in packets)
    assert [text.count(f"| Term {n:02} |") for n in range(24)] == [1] * 24
    units = [unit for packet in packets for unit in packet.units]
    assert len(units) > 1
    for unit in units[1:]:
        assert "Term 00" not in unit["text"] and "Term 00" not in unit["excerpt"][: unit["lead"]]
        assert "|" not in unit["text"]


@pytest.mark.parametrize("size", [160, 4096])
@pytest.mark.parametrize("kind", ["docx", "pptx", "html", "rtf"])
def test_a_title_names_the_rows_of_a_table_without_names(tmp_path, kind, size):
    rows = [["Words of the northern board"], *terms(0, 24), ["Words of the southern board"], *terms(24, 48)]
    path = write_rows(tmp_path / f"terms.{kind}", rows)
    packets = tables(path, size)
    units = [unit for packet in packets for unit in packet.units]
    assert len(units) > 3
    for text in [*(p["text"] for p in packets), *(u["text"] for u in units), *(u["excerpt"] for u in units)]:
        side = None
        for line in text.split("\n"):
            if found := re.search("Words of the (northern|southern) board", line):
                side = found[1]
            elif found := re.search(r"Term (\d\d)", line):
                assert side == ("northern" if int(found[1]) < 24 else "southern"), text


def test_a_caption_stands_on_its_own_line_and_once_in_full(tmp_path):
    caption = "Table 3. Coal that the depots of the north and of the south took in, by region, year and kind of weight"
    caption += (
        ", as the keepers of the yards wrote it down at the end of each month in the books of the board."
    )
    page = canvas(tmp_path / "caption.pdf")
    write(page, 60, 40, ["Coal in the depots"], "Helvetica-Bold", 14)
    cut = caption.index("weight")
    write(page, 60, 70, [caption[: cut - 1], caption[cut:]], size=9.0)
    rows, spans = depots()
    grid(page, rows, 60, 100, [80, 90, 70, 70, 70, 70], header=2, spans=spans)
    page.showPage()
    page.save()
    packets = tables(tmp_path / "caption.pdf", 400)
    assert len(packets) > 1
    first, *later = (packet["text"].split("\n") for packet in packets)
    assert first[:3] == ["## Coal in the depots", caption, NAMES]
    for lines in later:
        assert lines[0] == "## Coal in the depots" and lines[2] == NAMES
        assert lines[1].endswith("…") and caption.startswith(lines[1][:-1]) and len(lines[1]) <= 121
    # Only the passage that shows all of it cites it.
    assert [
        sum(e["kind"] == "caption" for e in p["evidence"] if "kind" in e) or len(p["evidence"]) - 1
        for p in packets
    ] == [
        1,
        *[0] * len(later),
    ]


@pytest.mark.parametrize("kind", ["docx", "csv", "html", "pdf"])
def test_no_hit_is_longer_than_an_excerpt(tmp_path, kind):
    """The search leaves out the amounts of a table, and a hit gives them. It is the hit that has to fit."""
    head = ["Depot", *(f"Yard {n}" for n in range(1, 6))]
    rows = [[f"Depot {n:02}", *(f"{n}{k}7,{k}{n}4" for k in range(1, 6))] for n in range(1, 41)]
    path = tmp_path / f"yards.{kind}"
    if kind == "docx":
        word(path, ([head, *rows], []))
    elif kind == "csv":
        path.write_text("\n".join(";".join(row) for row in [head, *rows]))
    elif kind == "html":
        cells = "".join(f"<tr>{''.join(f'<td>{v}</td>' for v in row)}</tr>" for row in rows)
        path.write_text(f"<table><tr>{''.join(f'<th>{v}</th>' for v in head)}</tr>{cells}</table>")
    else:
        page = canvas(path)
        grid(page, [head, *rows], 60, 40, [80, 80, 80, 80, 80, 80])
        page.showPage()
        page.save()
    (packet,) = tables(path, 4096)
    assert count_tokens(packet["text"]) > 600
    assert all(count_tokens(unit["excerpt"]) <= 384 for unit in packet.units)
    found = [
        n for unit in packet.units for n in re.findall(r"Depot (\d\d)", packet["text"][slice(*unit["span"])])
    ]
    assert found == [f"{n:02}" for n in range(1, 41)]


def pages(path, parts):
    """A PDF with one ruled table of three columns on each page. The first one has bold names."""
    page = canvas(path)
    for n, rows in enumerate(parts):
        grid(page, rows, 60, 60, [160, 140, 140], header=0 if n else 1)
        page.showPage()
    page.save()
    return path


def test_a_caption_below_the_table_stands_above_each_part_of_it(tmp_path):
    caption = "Table 7. Coal of the depots in tonnes"
    rows = [["Depot", "Winter", "Summer"], *([f"Depot {n:02}", f"{n}17", f"{n}27"] for n in range(1, 31))]
    page = canvas(tmp_path / "below.pdf")
    # A document prints its captions on one side: the reader needs two of them to know which.
    end = grid(page, rows, 60, 40, [160, 140, 140])
    end = write(page, 60, end + 4, [caption], size=9.0)
    end = grid(
        page,
        [["Yard", "Rail", "Road"], ["Yard 1", "71", "72"], ["Yard 2", "81", "82"]],
        60,
        end + 30,
        [160, 140, 140],
    )
    write(page, 60, end + 4, ["Table 8. Yards by rail and road"], size=9.0)
    page.showPage()
    page.save()
    packets = [
        p for p in tables(tmp_path / "below.pdf", 160) if "| Depot 0" in p["text"] or "| Depot 1" in p["text"]
    ]
    assert len(packets) > 1
    for packet in packets:
        assert packet["text"].startswith(f"{caption}\n| Depot | Winter | Summer |"), packet["text"]
        assert all(caption in unit["text"] and caption in unit["excerpt"] for unit in packet.units)


def test_a_later_part_takes_the_names_of_the_last_part_that_has_some(tmp_path):
    """Its own first row is no header, whether or not the part before it had one to compare it with."""
    words = ["meets each month", "keeps the books", "is open to all"]
    parts = [[["Office", "Task", "Remark"]], [], []]
    parts = [
        head + [[f"Office {k}{n}", words[n % 3], words[(n + k) % 3]] for n in range(38)]
        for k, head in enumerate(parts)
    ]
    path = pages(tmp_path / "offices.pdf", parts)
    assert [part["page"] for part in doctwill.load(path).metadata["table_parts"]] == [2, 3]
    packets = tables(path, 256)
    assert len(packets) > 4
    for packet in packets:
        assert "| Office | Task | Remark |\n| --- | --- | --- |" in packet["text"], packet["text"]
        for unit in packet.units:
            assert "Office  Task  Remark" in unit["text"] and "| Office | Task | Remark |" in unit["excerpt"]
    text = "\n".join(packet["text"] for packet in packets)
    assert all(text.count(f"| Office {k}{n} |") == 1 for k in range(3) for n in range(38))


def test_a_graph_from_another_process_cuts_the_text_of_its_tables(tmp_path):
    """The native document stays where it was read."""
    import pickle

    from doctwill.layout import read_layout

    rows, spans = depots()
    path = word(tmp_path / "depots.docx", ("Coal in the depots", "Heading 1"), (rows, spans))
    graph = pickle.loads(pickle.dumps(read_layout(path)))
    text = "\n".join(chunk.text for chunk in graph.chunks(400))
    assert all(f"Depot {n:02}" in text for n in range(1, 26))


@pytest.mark.parametrize("rows", [[["", ""], ["", ""]], [["", ""], ["", ""], ["", ""]]])
@pytest.mark.parametrize("spans", [[], [((0, 0), (1, 0))]])
def test_a_heading_stays_where_its_table_is_empty(tmp_path, rows, spans):
    """A table without any text has no passage, and nothing else shows its heading."""
    alone = word(tmp_path / "alone.docx", ("Rules of the yard", "Heading 1"), (rows, spans))
    (item,) = doctwill.ingest(alone)
    assert [packet["text"] for packet in item.chunks] == ["# Rules of the yard"]
    within = [
        ("Rules", "Heading 1"),
        ("Of the yard", "Heading 2"),
        (rows, spans),
        ("Next", "Heading 1"),
        "Text.",
    ]
    (item,) = doctwill.ingest(word(tmp_path / "within.docx", "Some words.", *within))
    assert "\n".join(packet["text"] for packet in item.chunks).count("Of the yard") == 1
    # The signs of a rule can be the text of a cell.
    dashes = [["-", "-"], ["-", "-"]]
    (item,) = doctwill.ingest(word(tmp_path / "dashes.docx", ("Rules", "Heading 1"), (dashes, spans)))
    assert [packet["text"].split("\n")[0] for packet in item.chunks] == ["# Rules"]
    assert "| - | - |" in item.chunks[0]["text"]
