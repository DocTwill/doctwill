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
