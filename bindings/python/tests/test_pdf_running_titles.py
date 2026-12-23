"""Titles that a file repeats at the top of its pages: running heads that stay in the text."""

import doctwill
from test_pdf_bold_titles import levels
from test_pdf_paint import canvas
from test_pdf_section_numbers import BODY, headings

BOATS, NETS, DUES = "Yearbook of boats", "Yearbook of nets", "Yearbook of harbour dues"


def book(path, heads, *, font="Helvetica-Bold", size=13, first=None, under=None, lower=11):
    """A book with a line above the text of each page, or None. `first` stands above it, `under` below."""
    page = canvas(path)
    for number, head in enumerate(heads):
        if first:
            page.setFont("Helvetica", 10)
            page.drawString(72, 775, first[number])
        if head:
            page.setFont(font, size)
            page.drawString(72, 750, head)
        y = 715
        if under and under[number]:
            page.setFont("Helvetica-Bold", lower)
            page.drawString(72, y, under[number])
            y -= 28
        page.setFont("Helvetica", 11)
        for part in range(3):
            for line in BODY:
                page.drawString(72, y, f"{line} {number} {part}")
                y -= 14
            y -= 14
        page.showPage()
    page.save()
    return path


def test_a_title_that_the_next_pages_repeat_is_a_heading_once(tmp_path):
    heads = [BOATS] * 3 + [NETS] * 4 + [DUES] * 3
    path = book(tmp_path / "book.pdf", heads)
    assert headings(path) == [BOATS, NETS, DUES]
    # The words of the others stay in the text, those over four pages in the metadata.
    doc = doctwill.load(path)
    lines = doc.content.split("\n\n")
    assert [lines.count(name) for name in (BOATS, NETS, DUES)] == [2, 0, 2]
    assert [line["text"] for line in doc.metadata["page_furniture"]] == [NETS] * 3


def test_left_and_right_pages_have_running_heads_of_their_own(tmp_path):
    assert headings(book(tmp_path / "sides.pdf", [BOATS, NETS] * 3 + [None] * 9)) == [BOATS, NETS]


def test_a_title_that_comes_back_later_is_a_heading_again(tmp_path):
    heads = [BOATS] * 3 + [None] * 4 + [BOATS] * 3 + [None] * 4
    assert headings(book(tmp_path / "back.pdf", heads)) == [BOATS, BOATS]


def test_a_title_on_two_pages_is_a_heading_on_both(tmp_path):
    assert headings(book(tmp_path / "two.pdf", [BOATS] * 2 + [None] * 4)) == [BOATS, BOATS]


def test_a_title_in_large_letters_is_one_on_each_page_of_a_catalogue(tmp_path):
    heads = [BOATS] * 4 + [None] * 6
    assert headings(book(tmp_path / "large.pdf", heads, size=20)) == [BOATS] * 4


def test_a_title_below_other_words_is_one_on_each_page(tmp_path):
    """Every page describes another thing and has a title for the same part of it."""
    names = ["Anchor", "Compass", "Lantern", "Sail", "Rudder", "Oar"]
    path = book(tmp_path / "things.pdf", ["Features"] * 4 + [None] * 2, first=names)
    assert headings(path) == ["Features"] * 4


def test_the_title_of_slides_is_a_heading_on_each(tmp_path):
    path = tmp_path / "slides.pdf"
    page = canvas(path)
    page.setPageSize((720, 540))
    for number in range(8):
        page.setFont("Helvetica-Bold", 26)
        page.drawString(60, 480, "Dues of the harbour" if 2 <= number < 6 else f"Slide {number} of boats")
        page.setFont("Helvetica", 20)
        for row in range(4):
            page.drawString(60, 420 - 40 * row, f"The captain pays line {row} of part {number} at noon")
        page.showPage()
    page.save()
    assert headings(path).count("Dues of the harbour") == 4


def test_the_text_below_a_repeated_title_belongs_to_the_section_before(tmp_path):
    under = ["Nets and ropes", None, None, "Sails", None, None, *[None] * 7]
    path = book(tmp_path / "sections.pdf", [BOATS] * 6 + [None] * 7, under=under)
    (doc,) = doctwill.ingest(path, chunk_size=300)
    texts = [text for text, _ in doc.records() if f"{BODY[0]} 2 0" in text]
    assert texts and all("Nets and ropes" in text for text in texts)


def test_a_repeated_title_does_not_part_the_sections_below_the_first(tmp_path):
    """The number says that they belong to it: their letters are those of the title."""
    title, under = "2. Boats of the harbour", [None] * 13
    under[2], under[4] = "2.1 Nets and ropes", "2.2 Sails"
    path = book(tmp_path / "numbers.pdf", [title] * 6 + [None] * 7, under=under, lower=13)
    assert levels(path) == [(title, 1), ("2.1 Nets and ropes", 2), ("2.2 Sails", 2)]


def test_a_title_beyond_all_heights_does_not_lose_the_file(tmp_path):
    """Four of the six numbers of its matrix are lost in a damaged file, and its letters reach up without end."""
    path = tmp_path / "damaged.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 1)
    page.addLiteral(f"BT 162180 16256891994 Tm ({BOATS}) Tj ET")
    page.setFont("Helvetica", 11)
    for number, line in enumerate(BODY):
        page.drawString(72, 700 - 14 * number, line)
    page.save()
    assert BODY[0] in doctwill.load(path).content
