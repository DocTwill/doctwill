"""Rows of a table in which two texts stand almost as close together as two words.

Such a row was read with both texts in one cell, and the next column had none. The other rows
show where that column begins or ends, and the gap in the crowded row is there too.
"""

import doctwill
import pytest
from test_pdf_paint import canvas, rows, width

SIZE = 9
CODES = [
    ("1.01", "Boats and their sheds", "7,227", "7,191"),
    ("1.01.01", "Oars", "367", "690"),
    ("1.01.02", "Sails, ropes and nets", "4,004", "4,158"),
    ("1.01.02.01.03", "Lamps", "154", "117"),
    ("1.01.02.01.04", "Money for the men who look after the quay", "100", "110"),
    ("1.01.03", "Clocks", "1,554", "1,334"),
    ("1.01.04", "Paint", "253", "261"),
]


def draw(path, lines, second=None):
    """Codes, names that begin `second` points behind the longest code, and two amounts."""
    page = canvas(path)
    page.setFont("Helvetica", SIZE)
    page.drawString(
        56, 740, "The harbour of the lakes keeps a list of what it owns, and this is the page of its boats."
    )
    name = 56 + max(width(code, SIZE) for code, *_ in lines) + second
    for n, (code, text, first, last) in enumerate(lines):
        y = 700 - 15 * n
        page.drawString(56, y, code)
        page.drawString(name, y, text)
        page.drawRightString(420, y, first)
        page.drawRightString(500, y, last)
    page.save()
    return path


@pytest.mark.parametrize("gap", [5, 6])
def test_a_long_code_does_not_take_the_name_beside_it(tmp_path, gap):
    path = draw(tmp_path / "codes.pdf", CODES, gap)
    assert rows(doctwill.load(path).content) == [list(line) for line in CODES]


def amounts(path, gap, title=None):
    """Three amounts beside each name, one below the other at their last digits. One row has long ones."""
    lines = [
        ("Boats", "1,200", "900", "2,100"),
        ("Sails and ropes", "310", "4,100", "4,410"),
        ("Quay", "7,418,220", "29,250,000", "36,668,220"),
        ("Oars", "96", "88", "184"),
        ("Lamps", "5,150", "6,020", "11,170"),
        ("Clocks", "41", "1,000", "1,041"),
    ]
    page = canvas(path)
    page.setFont("Helvetica", SIZE)
    page.drawString(
        56, 740, "The harbour of the lakes counts its money at the end of each year, and then once more."
    )
    if title:
        page.drawString(56, 715, title)
    ends = [260]
    for text in lines[2][2:]:
        ends.append(ends[-1] + gap + width(text, SIZE))
    for n, (name, *values) in enumerate(lines):
        y = 700 - 15 * n
        page.drawString(56, y, name)
        for x, value in zip(ends, values, strict=True):
            page.drawRightString(x, y, value)
    page.save()
    return path, lines


@pytest.mark.parametrize("gap", [4.5, 5, 7])
def test_each_amount_of_a_crowded_row_stands_in_its_own_column(tmp_path, gap):
    path, lines = amounts(tmp_path / "amounts.pdf", gap)
    assert rows(doctwill.load(path).content) == [list(line) for line in lines]


@pytest.mark.parametrize("text", [".......... ..........", "* * *", "\u2022 \u2022"])
def test_a_table_with_only_dots_to_write_on_is_read(tmp_path, text):
    page = canvas(tmp_path / "dots.pdf")
    page.setFont("Helvetica", SIZE)
    page.drawString(72, 700, "The pilots write the names of their boats on the dots.")
    for n in range(4):
        page.line(72, 650 - 20 * n, 372, 650 - 20 * n)
    for x in (72, 222, 372):
        page.line(x, 650, x, 590)
    for n in range(3):
        page.drawString(80, 636 - 20 * n, text)
    page.save()
    assert "names of their boats" in doctwill.load(tmp_path / "dots.pdf").content
