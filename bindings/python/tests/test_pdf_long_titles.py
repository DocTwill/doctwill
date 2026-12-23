"""Titles of a PDF that go over two lines of a narrow column."""

import doctwill
import pytest
from test_pdf_bold_titles import levels
from test_pdf_paint import canvas, width

WIDTH, SIZE = 153, 9.5
TEXT = (
    "Two people share one post in the harbour office and agree on their hours, their work and all that "
    "they have to answer for. To the others they are one and the same person at the desk, and that is what "
    "makes this way of work so good for the ships that come in with the tide."
)


def column(page, x, titles, *, centred=False):
    """A narrow column of justified text, and titles with more of it below them."""

    def line(words, y, full=True):
        wide = WIDTH - sum(width(word, SIZE) for word in words)
        step, at = wide / (len(words) - 1) if full else 3, x
        for word in words:
            page.drawString(at, y, word)
            at += width(word, SIZE) + step

    def text(y):
        page.setFont("Helvetica", SIZE)
        words, room = [], WIDTH
        for word in TEXT.split():
            need = width(word, SIZE) + 3
            if need > room + 3:
                line(words, y)
                words, room, y = [], WIDTH, y - 12
            words, room = [*words, word], room - need
        line(words, y, full=False)
        return y - 12

    y = text(760)
    for title in titles:
        y -= 13
        page.setFont("Helvetica-Bold", 11)
        for part in title:
            if centred:
                page.drawCentredString(x + WIDTH / 2, y, part)
            else:
                page.drawString(x, y, part)
            y -= 12
        y = text(y - 11)


def grid(page):
    page.grid([60, 130, 213], [300, 320, 340])
    page.setFont("Helvetica", SIZE)
    for x, y, word in [(64, 326, "Post"), (134, 326, "Hours"), (64, 306, "Harbour"), (134, 306, "Twenty")]:
        page.drawString(x, y, word)


def painted(path, title):
    """Three columns, the second one with this title. The table has a page read in the order of its painting."""
    page = canvas(path)
    for x in (60, 230, 400):
        column(page, x, [title] if x == 230 else [])
    grid(page)
    page.save()
    return path


@pytest.mark.parametrize(
    ("title", "found"),
    [
        (["Fewer hours, and shared", "Responsibility"], ["Fewer hours, and shared Responsibility"]),
        (["Results", "Study of the harbour"], ["Results", "Study of the harbour"]),
    ],
)
def test_a_title_goes_on_where_its_next_word_has_no_room(tmp_path, title, found):
    path = painted(tmp_path / "columns.pdf", title)
    assert [words for words, _ in levels(path)] == found


def test_short_lines_above_a_text_stay_apart(tmp_path):
    # No title goes on in capitals, and the widest line of a newsletter does not show its margin.
    lines = ["Book club", "Tuesday at seven", "At the home of", "Nancy Miller", "14 East Harbour Street 2b"]
    lines += ["THE OLD LIGHTHOUSE", "How it was built", "Jane Doe"]
    content = doctwill.load(painted(tmp_path / "newsletter.pdf", lines)).content
    assert [line.strip("#* ") for line in content.splitlines() if line.strip("#* ") in lines] == lines


def test_lines_in_the_middle_of_a_column_stay_apart(tmp_path):
    # "Dr." has room behind the line above it, measured from the column and not from the other lines.
    lines = ["Lectures on Sunday", "At Half Past Eleven", "The Old Boat House", "14 East Harbour Street"]
    lines += ["THE OLD HARBOUR", "How Our Harbour Grew", "Dr. Jane Doe"]
    page = canvas(tmp_path / "lectures.pdf")
    for x in (35, 220, 405):
        column(page, x, [lines, ["Books"]] if x == 220 else [["Books"], ["Boats"]], centred=True)
    grid(page)
    page.save()
    content = doctwill.load(tmp_path / "lectures.pdf").content
    assert [line.strip("#* ") for line in content.splitlines() if line.strip("#* ") in lines] == lines
