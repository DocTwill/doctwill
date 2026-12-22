"""The heading that a passage carries is the last one before it on the page, and no other."""

import itertools

import doctwill
import pytest
from doctwill.layout import read_layout
from test_pdf_paint import canvas, width

WORDS = (
    "the mine at the river sold more ore than in the year before while the works in the north stood still for"
    " most of the summer and the port took in the rest of the metal for the makers of wire and tube"
).split()
YEARS = ["Main figures of the year", "2026", "2027", "2028", "2029"]
ROWS = ["Output of the mines", "Imports of ore", "Exports of metal", "Sales from stock", "Use in the country"]
COLUMNS = (50, 330, 390, 450, 510)


def lines(count, room, start=0):
    """Lines of running text that fill a column."""
    words = itertools.islice(itertools.cycle(WORDS), start, None)
    word = next(words)
    for _ in range(count):
        line = []
        while width(" ".join([*line, word])) < room:
            line.append(word)
            word = next(words)
        yield " ".join(line)


def text(page, x, y, count, room, start=0):
    page.setFont("Helvetica", 10)
    for line in lines(count, room, start):
        page.drawString(x, y, line)
        y -= 12
    return y - 12


def title(page, x, y, words, size=13):
    page.setFont("Helvetica-Bold", size)
    page.drawString(x if x is not None else (612 - len(words) * size * 0.68) / 2, y, words)
    return y - 2 * size


def figures(page, y, first):
    for r, row in enumerate([YEARS, *([name, *(first + 9 * r + k for k in range(4))] for r, name in enumerate(ROWS))]):
        page.setFont("Helvetica-Bold" if r == 0 else "Helvetica", 10)
        for x, value in zip(COLUMNS, row, strict=True):
            page.drawString(x, y, str(value))
        y -= 12
    return y - 12


def headings(path, words):
    """The headings above the passages that hold some words, from the outermost to the innermost."""
    graph = read_layout(path)
    names = {b.id: b for b in graph.blocks}
    found = []
    for block in graph.blocks:
        if words in block.text and block.kind != "heading":
            above, at = [], names.get(block.parent)
            while at is not None:
                above.insert(0, at.text)
                at = names.get(at.parent)
            found.append(above)
    return found


@pytest.mark.parametrize("beside", ["", "12", "both"])
def test_a_title_in_the_middle_of_a_page_heads_the_table_below(tmp_path, beside):
    page = canvas(tmp_path / "metals.pdf")
    y = title(page, None, 740, "Metals of the country", 24)
    figures(page, text(page, 50, y, 6, 510), 100)
    page.showPage()
    y = title(page, None, 740, "Tin")
    if beside:
        # A number or a date on the line of the title is no column.
        page.setFont("Helvetica", 9)
        page.drawString(50, 740, "12")
    if beside == "both":
        # Neither are two texts side by side below it.
        text(page, 50, y, 8, 240)
        y = text(page, 320, y, 8, 240, 5)
    figures(page, text(page, 50, y, 6, 510, 3), 500)
    page.save()
    assert headings(tmp_path / "metals.pdf", "500") == [["Metals of the country", "Tin"]]
    (passage,) = (c["text"] for c in doctwill.convert(tmp_path / "metals.pdf", to="chunks") if "| 500 |" in c["text"])
    assert "Tin" in passage.partition("|")[0]
    (item,) = doctwill.ingest(tmp_path / "metals.pdf")
    (unit,) = (u["text"] for p in item.chunks for u in p.units if "500" in u["excerpt"])
    assert "Tin" in unit


def test_a_heading_of_the_right_column_does_not_head_the_text_below_both_columns(tmp_path):
    page = canvas(tmp_path / "columns.pdf")
    y = title(page, None, 740, "Review of the year", 24)
    text(page, 50, y, 30, 240)
    below = text(page, 320, y, 12, 240, 5)
    end = text(page, 320, title(page, 320, below, "Exports"), 14, 240, 9)
    page.setFont("Helvetica", 10)
    for n, line in enumerate(lines(4, 510, 2)):
        page.drawString(50, end - 60 - 12 * n, line if n else "Below " + line[: len(line) * 9 // 10])
    page.showPage()
    # The column goes on.
    page.setFont("Helvetica", 10)
    page.drawString(50, 740, "Later sales went to the ports of the south.")
    page.save()
    assert headings(tmp_path / "columns.pdf", "Below") == [["Review of the year"]]
    assert headings(tmp_path / "columns.pdf", "Later") == [["Review of the year", "Exports"]]
    assert headings(tmp_path / "columns.pdf", "summer")[-2][-1] == "Exports"
