"""Each entry of contents has the box of its own line, also where the page looks like a table."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas

FONT, SIZE, HEIGHT = "Times-Roman", 11, 842
LEFT, RIGHT, TOP, STEP = 72, 432, 730, 16
ENTRIES = [
    ("Chapter 1", "The Mill by the River", 3),
    ("Chapter 2", "Flour and Water", 5),
    ("Chapter 3", "The Flood", 9),
    ("Chapter 4", "Repairs in the Winter", 9),
    ("Chapter 5", "The Second Wheel", 12),
    ("Chapter 6", "Who Paid the Miller", 17),
]


def draw(path, name, title):
    """Contents without leaders: the page of an entry stands far behind its title."""
    canvas = Canvas(str(path), pagesize=(595, HEIGHT), invariant=1)
    canvas.setFont("Times-Bold", 16)
    canvas.drawString(LEFT, TOP + 40, name)
    canvas.setFont(FONT, SIZE)
    for i, (label, words, page) in enumerate(ENTRIES):
        y = TOP - STEP * i
        canvas.drawString(LEFT, y, label)
        canvas.drawString(title, y, words)
        canvas.drawRightString(RIGHT, y, str(page))
    for _ in range(30):
        canvas.showPage()
    canvas.save()


@pytest.mark.parametrize("title", [LEFT + 60, LEFT + 110])
@pytest.mark.parametrize("name", ["Contents", "Inhalt"])
def test_an_entry_has_a_box_of_its_own(tmp_path, name, title):
    draw(tmp_path / "book.pdf", name, title)
    document = doctwill.load(tmp_path / "book.pdf")
    content = document.content.encode()
    boxes = document.metadata["block_boxes"]
    found = {}
    for i, block in enumerate(document.blocks):
        found[content[block["start"] : block["end"]].decode()] = boxes.get(str(i))
    for i, (label, words, page) in enumerate(ENTRIES):
        left, top, right, bottom = found[f"{label} {words}\t{page}"]
        line = HEIGHT - (TOP - STEP * i)
        assert top < line <= bottom + 1 and bottom - top < STEP, (top, bottom, line)
        assert abs(left - LEFT) < 2 and abs(right - RIGHT) < 2, (left, right)
