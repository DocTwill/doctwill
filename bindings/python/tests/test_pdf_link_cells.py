"""Addresses of links whose words stand in the cells of a table."""

import re

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas
ADDRESS = "https://example.org/{}"
PORTS = ["Eastport", "Westport", "Northport", "Southport"]


def table(page, xs, top, rows, wide=()):
    """A table with drawn lines. The first cell of the rows in `wide` reaches over two columns. A cell is a
    text, or the lines of a text with an address for each."""
    height = 14 + 12 * max(len(cell) if isinstance(cell, list) else 1 for row in rows for cell in row)
    page.setFont("Helvetica", 9)
    for r, row in enumerate(rows):
        y = top - height * r
        edges = [xs[0], *xs[2:]] if r in wide else xs
        for x, right, cell in zip(edges[:-1], edges[1:], row, strict=True):
            page.rect(x, y - height, right - x, height, stroke=1, fill=0)
            for i, (words, address) in enumerate(cell if isinstance(cell, list) else [(cell, None)]):
                page.drawString(x + 4, y - 14 - 12 * i, words)
                if address:
                    area = (
                        x + 3,
                        y - 17 - 12 * i,
                        x + 5 + page.stringWidth(words, "Helvetica", 9),
                        y - 6 - 12 * i,
                    )
                    page.linkURL(address, area, relative=0, thickness=0)
    return top - height * len(rows)


def line(doc, word):
    (found,) = [line for line in doc.content.split("\n") if word in line]
    return found


@pytest.mark.parametrize("merged", [False, True])
def test_the_cells_of_a_table_keep_their_links(tmp_path, merged):
    path = tmp_path / "ports.pdf"
    page = canvas(str(path))
    head = [["Ports of the coast", "Papers"]] if merged else [["Port", "Office", "Papers"]]
    rows = [
        [
            port,
            [(f"{port.lower()}@example.org", f"mailto:{port.lower()}@example.org")],
            [("Rules", ADDRESS.format(port))],
        ]
        for port in PORTS
    ]
    y = table(page, (72, 180, 330, 500), 700, head + rows, wide=(0,) if merged else ())
    page.drawString(72, y - 40, "The offices are open from eight to four on all days of the week but Sunday.")
    page.save()
    doc = doctwill.load(path)
    assert ("colspan" in doc.content) == merged
    # Each row has its own address for the same word.
    for port in PORTS:
        mail = f"{port.lower()}@example.org"
        assert f"[{mail}](mailto:{mail})" in line(doc, port)
        assert f"[Rules]({ADDRESS.format(port)})" in line(doc, port)
    # The values of the cells are what the page shows, and the blocks hold their text.
    (found,) = doc.tables
    assert "](" not in str(found)
    raw = doc.content.encode()
    texts = [raw[block["start"] : block["end"]].decode() for block in doc.blocks]
    assert texts[-1].startswith("The offices are open") and texts[-1].endswith("but Sunday.")
    assert sum(text.count("](") for text in texts) == 8


def test_words_that_also_stand_without_a_link_stay_plain_where_no_neighbour_tells_them_apart(tmp_path):
    path = tmp_path / "papers.pdf"
    page = canvas(str(path))
    rows = [
        ["Port", "Papers"],
        ["", "Rules"],
        ["", [("Rules", ADDRESS.format("rules"))]],
        ["Eastport", "none"],
    ]
    table(page, (72, 180, 330), 700, rows)
    page.save()
    assert "](" not in doctwill.load(path).content


def test_a_link_over_two_lines_of_a_cell(tmp_path):
    path = tmp_path / "lines.pdf"
    page = canvas(str(path))
    long = [
        ("Rules of the harbour for", ADDRESS.format("rules")),
        ("boats with two masts", ADDRESS.format("rules")),
    ]
    rows = [["Port", "Papers"], ["Eastport", long], ["Westport", [("(see there)", ADDRESS.format("there"))]]]
    table(page, (72, 180, 330), 700, rows)
    page.save()
    text = doctwill.load(path).content
    linked = re.findall(r"\[([^\]]*)\]\(([^)]*)\)", text)
    assert " ".join(words for words, address in linked if address.endswith("rules")) == (
        "Rules of the harbour for boats with two masts"
    )
    assert linked[-1] in {("(see there)", ADDRESS.format("there")), ("see there", ADDRESS.format("there"))}


@pytest.mark.parametrize(
    "words",
    [
        "[PDF] Rules of the harbour",
        "Rules of the harbour (see [4] and [5",
        " and ".join(f"rule {n}" for n in range(9, 90)),
    ],
)
def test_a_link_of_the_text_stays_one_link_beside_those_of_a_table(tmp_path, words):
    path = tmp_path / "beside.pdf"
    page = canvas(str(path), pagesize=(3000, 792))
    page.setFont("Helvetica", 9)
    page.drawString(72, 740, "Read " + words + " before you leave.")
    x = 72 + page.stringWidth("Read ", "Helvetica", 9)
    page.linkURL(
        ADDRESS.format("words"), (x, 737, x + page.stringWidth(words, "Helvetica", 9), 749), relative=0
    )
    table(page, (72, 180, 330), 700, [["Port", "Papers"], ["Eastport", [("Fees", ADDRESS.format("fees"))]]])
    page.save()
    text = doctwill.load(path).content
    assert f"[Fees]({ADDRESS.format('fees')})" in text
    assert text.count(f"]({ADDRESS.format('words')})") == 1
    assert "\\[[" not in text and text.count("](") == 2
