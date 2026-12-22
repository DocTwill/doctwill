"""Tables of contents of a PDF: each entry stands by itself, with its title and the number of its page."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas

FONT, SIZE = "Times-Roman", 11
LEFT, RIGHT = 72, 432

TITLES = ["The Mill by the River", "The Flood", "The Second Wheel", "The Oven in the Cellar"]


def blocks(path):
    return [b.strip() for b in doctwill.load(path / "a.pdf").content.split("\n\n") if b.strip()]


def entry(title, number, room=RIGHT - LEFT):
    """An entry whose leaders fill its line."""
    width = Canvas("").stringWidth
    room -= width(f"{title}  {number}", FONT, SIZE)
    return f"{title} {'.' * int(room / width('.', FONT, SIZE))} {number}"


def page(path, lines, step=14.0):
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    for i, line in enumerate(lines):
        canvas.drawString(LEFT, 760 - step * i, line)
    canvas.save()
    return blocks(path)


def test_the_number_of_a_page_can_have_two_parts(tmp_path):
    lines = [entry(title, number) for title, number in zip(TITLES, ("S-1", "S-4", "S-12", "S-45"))]
    assert page(tmp_path, lines) == lines


def test_an_entry_can_begin_with_a_small_letter(tmp_path):
    lines = [entry(title, 10 * i) for i, title in enumerate(["set_mill.cgi", "wheel.cgi", "flood.cgi"], 1)]
    assert page(tmp_path, lines) == lines


def test_a_text_goes_on_below_a_row_of_points(tmp_path):
    # The number of a form stands in its sentence, and the next line goes on with that.
    lines = [entry("The miller, who was born in Oldenbruck, paid the sum of", 40), "for the wheel."]
    assert page(tmp_path, lines) == [" ".join(lines)]


@pytest.mark.parametrize("numbers", [(3, 7, 12, 15), ("v", "xviii", 1, 4), ("4-1", "4-3", "4-10", "5-2")])
def test_words_below_each_other_are_no_columns_of_contents(tmp_path, numbers):
    # "The" stands at the beginning of each entry, and so do the second words.
    lines = [entry(title, number) for title, number in zip(TITLES, numbers)]
    assert page(tmp_path, lines) == lines


SECTIONS = ["Mills", "Dams", "Floods", "Ovens", "Bread", "Boats", "Nets", "Roofs", "Barns", "Wells", "Roads", "Tolls"]


def test_two_columns_of_contents_are_read_one_after_the_other(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    entries = [entry(title, 3 * i, 200) for i, title in enumerate(SECTIONS, 1)]
    for x, column in ((60, entries[:6]), (330, entries[6:])):
        for i, line in enumerate(column):
            canvas.drawString(x, 700 - 14 * i, line)
    canvas.save()
    assert blocks(tmp_path) == entries


def test_the_fields_of_an_entry_can_be_painted_one_by_one(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    want = []
    for i, title in enumerate(SECTIONS):
        y, number, page = 740 - 16 * i, f"{i // 4 + 1}.{i % 4 + 1}", str(3 * i + 4)
        end = 110 + canvas.stringWidth(title + " ")
        points = "." * int((400 - end) / canvas.stringWidth("."))
        canvas.drawString(72, y, number)
        canvas.drawString(110, y, title)
        canvas.drawString(end, y, points)
        canvas.drawRightString(RIGHT, y, page)
        want.append(f"{number} {title} {points} {page}")
    canvas.save()
    assert blocks(tmp_path) == want
