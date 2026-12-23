"""Titles that look like the text of a PDF: the contents of the file name them, with their pages."""

import doctwill
import pytest
from test_pdf_bold_titles import levels
from test_pdf_paint import canvas
from test_pdf_section_numbers import BODY

TITLES = ["Soil samples", "Water of the harbour", "Air over the town", "Boats and nets", "Prices of fish"]


def book(path, *, cover=2, entries=None, titles=TITLES, font="Helvetica", before=(), looks=()):
    """A cover, the contents, and a page for each title in the type of the text. The numbers of the pages
    begin with 1 behind the first `cover` pages."""
    page = canvas(path)
    entries = enumerate(TITLES, 1) if entries is None else entries
    page.setFont("Helvetica-Bold", 14)
    page.drawString(72, 760, "Contents")
    page.setFont("Helvetica", 11)
    for at, (number, title) in enumerate(entries):
        page.drawString(72, 720 - 20 * at, title)
        page.drawString(300, 720 - 20 * at, "." * 40)
        page.drawRightString(523, 720 - 20 * at, str(number))
    page.showPage()
    for number in range(1, cover):
        for at, line in enumerate(BODY):
            page.drawString(72, 700 - 14 * at, f"{line} {number}.")
        page.showPage()
    for number, title in enumerate(titles):
        y = 780
        text = [f"{line} {number}" for line in BODY]
        for line in [*text, "", *before, "", title, "", *text, *text]:
            page.setFont(*dict(looks).get(line, (font if line == title else "Helvetica", 11)))
            page.drawString(72, y, line)
            y -= 14 if line else 10
        page.showPage()
    page.save()
    return path


def found(path):
    doc = doctwill.load(path)
    text = doc.content.encode()
    heads = [b for b in doc.blocks if b["kind"] == "heading"]
    heads = [(b["source"]["page"], text[b["start"] : b["end"]].decode().lstrip("# ")) for b in heads]
    return [(page, words) for page, words in heads if words != "Contents"]


@pytest.mark.parametrize("cover", [1, 2, 4])
def test_contents_name_titles_in_the_type_of_the_text(tmp_path, cover):
    want = [(cover + number, title) for number, title in enumerate(TITLES, 1)]
    assert found(book(tmp_path / "book.pdf", cover=cover)) == want


def test_without_contents_they_are_text(tmp_path):
    assert found(book(tmp_path / "book.pdf", entries=[])) == []


def test_words_of_the_contents_on_another_page_are_none(tmp_path):
    """The numbers of four entries lead to their pages, the last one does not."""
    entries = [*enumerate(TITLES[:4], 1), (9, TITLES[4])]
    want = [(2 + number, title) for number, title in enumerate(TITLES[:4], 1)]
    assert found(book(tmp_path / "book.pdf", entries=entries)) == want


def test_numbers_that_lead_nowhere_name_none(tmp_path):
    entries = [(number * number + 2, title) for number, title in enumerate(TITLES, 1)]
    assert found(book(tmp_path / "book.pdf", entries=entries)) == []


def test_an_entry_can_have_the_number_of_a_title(tmp_path):
    entries = [(at, f"{at}. {title}") for at, title in enumerate(TITLES, 1)]
    want = [(2 + number, title) for number, title in enumerate(TITLES, 1)]
    assert found(book(tmp_path / "book.pdf", entries=entries)) == want


def test_the_numbers_of_the_contents_tell_the_levels(tmp_path):
    """The first chapter is set in the type of the text, the others in larger letters."""
    titles = ["1. Soil samples", "1.1 Depth", "2. Water of the harbour", "2.1 Boats", "3. Air over the town"]
    looks = {title: ("Helvetica-Bold", 14 - 2 * title.count(".1")) for title in titles[1:]}
    path = book(tmp_path / "book.pdf", entries=enumerate(titles, 1), titles=titles, looks=looks)
    assert levels(path) == [("Contents", 1), *zip(titles, [1, 2, 1, 2, 1], strict=True)]
