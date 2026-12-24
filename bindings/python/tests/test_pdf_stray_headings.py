"""Large and bold words that are no heading: on the page they do not belong together, or are not level."""

import doctwill
import pytest
from reportlab.pdfbase import pdfmetrics
from test_pdf_page_titles import tagged
from test_pdf_paint import canvas
from test_pdf_section_numbers import BODY, headings

HEAD = "Harbour Gazette, 8 May"
TITLE = "Dues of the boats"


def text(page, y, *, x=72, size=11):
    page.setFont("Helvetica", size)
    for line in BODY * 2:
        page.drawString(x, y, line)
        y -= 14
    return y - 20


def sheet(path, words, *, size=16, y=600):
    """A page with a title, a text and one line of words: (x, words) or (x, words, size) for each."""
    page = canvas(path)
    page.setFont("Helvetica-Bold", size)
    page.drawString(72, 740, TITLE)
    text(page, 710)
    for x, piece, *own in words:
        page.setFont("Helvetica-Bold", *(own or [size]))
        page.drawString(x, y, piece)
    if y > 200:
        text(page, y - 30)
    page.save()
    return path


def line(path, words, gap, *, size=16, y=600, scale=1):
    """The same with two pieces so many times their size apart, and a blank between them as for a tab. The
    letters of the second are `scale` times as large."""
    page = canvas(path)
    first, second = words
    x = 72 + pdfmetrics.stringWidth(f"{first} ", "Helvetica-Bold", size) + gap * size

    def row():
        page.setFont("Helvetica-Bold", size)
        page.addLiteral(f"BT 1 0 0 1 72 {y} Tm [({first}) {-500 * gap} ( )] TJ")
        page.addLiteral(f"{scale} 0 0 {scale} {x} {y} Tm ({second}) Tj ET")

    if y > 740:
        row()
    page.setFont("Helvetica-Bold", size)
    page.drawString(72, 740, TITLE)
    text(page, 710)
    if y < 740:
        row()
        text(page, y - 30)
    page.save()
    return path


@pytest.mark.parametrize(
    "words",
    [["Boat", "Captain", "Dues"], ["Date", "Captain", "Office"], ["Day", "First officer", "Time due"]],
)
def test_the_names_of_columns_are_no_heading(tmp_path, words):
    path = sheet(tmp_path / "columns.pdf", list(zip([72, 250, 460], words, strict=True)))
    assert headings(path) == [TITLE]
    # They stay in the text.
    assert " ".join(words) in " ".join(doctwill.load(path).content.split())


def test_a_heading_of_the_author_can_have_words_that_stand_apart(tmp_path):
    """The tags say nothing of a page on which they name no heading."""
    title = [(72, 740, 16, True, TITLE)]
    value = [(72, 600, 16, True, f"Berths of the harbour{' ' * 24}48")]
    texts = [[(72, y - 14 * i, 11, False, words) for i, words in enumerate(BODY * 2)] for y in (710, 570)]
    parts = [title, texts[0], value, texts[1]]
    drawn = " ".join(
        f"BT /{'FB'[bold]} {size} Tf {x} {y} Td ({words}) Tj ET"
        for part in parts
        for x, y, size, bold, words in part
    )
    drawn = drawn.replace(f"({value[0][-1]}) Tj", "[(Berths of the harbour) -3000 ( ) -3000 (48)] TJ")
    pages = [("", list(zip(["H1", "P", "H2", "P"], parts, strict=True))), (drawn, [])]
    path = tagged(tmp_path / "tagged.pdf", pages)
    assert headings(path) == [TITLE, "Berths of the harbour 48", TITLE]


@pytest.mark.parametrize(
    ("words", "y"),
    [(["Berths of the harbour", "48"], 600), (["Rules of the harbour", "Second edition"], 770)],
    ids=["value", "head"],
)
def test_two_words_far_apart_are_no_heading(tmp_path, words, y):
    """A value stands beside its name, and a running head has two parts."""
    path = line(tmp_path / "far.pdf", words, 6, y=y)
    assert headings(path) == [TITLE]
    path = line(tmp_path / "near.pdf", words, 0.5, y=y)
    assert len(headings(path)) == 2


@pytest.mark.parametrize(
    "words",
    [
        ["4.", "Nets and ropes"],
        ["Chapter 4", "Nets and ropes"],
        ["Yearbook of nets and ropes", "2019"],
        ["Nets", "and ropes"],
    ],
    ids=["number", "part", "year", "words"],
)
def test_a_title_can_have_a_gap(tmp_path, words):
    path = line(tmp_path / "gap.pdf", words, 6)
    assert "ropes" in " ".join(headings(path)[1:])


def test_a_title_can_have_smaller_words_at_the_edge(tmp_path):
    for y, count in ((600, 2), (770, 2)):
        path = line(tmp_path / f"{y}.pdf", ["Nets and ropes", "1 May"], 6, y=y, scale=0.7)
        assert len(headings(path)) == count


def test_a_heading_ends_with_its_line(tmp_path):
    """The text right below it is a paragraph of its own."""
    path = tmp_path / "ends.pdf"
    page = canvas(path)
    y = text(page, 740)
    page.setFont("Helvetica-Bold", 16)
    page.addLiteral(f"BT 1 0 0 1 72 {y} Tm [(Nets) -6000 (and ropes)] TJ ET")
    text(page, y - 30)
    page.save()
    assert headings(path) == ["Nets and ropes"]
    assert [block["kind"] for block in doctwill.load(path).blocks] == ["text", "heading", "text"]


def test_words_set_sideways_are_no_heading_beside_level_text(tmp_path):
    """The running head of a wide table stands at the side of its page."""
    path = tmp_path / "sideways.pdf"
    page = canvas(path, (792, 612))
    for number in range(4):
        page.setFont("Helvetica-Bold", 16)
        page.drawString(72, 540, f"Dues of year {number}")
        text(page, 510)
        page.saveState()
        page.translate(740, 300)
        page.rotate(90)
        page.setFont("Helvetica-Bold", 16)
        page.drawString(0, 0, HEAD)
        page.restoreState()
        page.showPage()
    page.save()
    assert headings(path) == [f"Dues of year {number}" for number in range(4)]
    doc = doctwill.load(path)
    assert doc.content.count(HEAD) == 1
    assert [line["text"] for line in doc.metadata["page_furniture"]] == [HEAD] * 3


def test_the_large_title_of_a_page_can_be_set_sideways(tmp_path):
    path = tmp_path / "large.pdf"
    page = canvas(path)
    page.saveState()
    page.translate(60, 400)
    page.rotate(90)
    page.setFont("Helvetica-Bold", 24)
    page.drawString(0, 0, TITLE)
    page.restoreState()
    text(page, 700, x=90)
    page.save()
    assert headings(path) == [TITLE]


def test_a_page_that_is_set_sideways_keeps_its_headings(tmp_path):
    path = tmp_path / "turned.pdf"
    page = canvas(path)
    page.translate(612, 0)
    page.rotate(90)
    page.setFont("Helvetica-Bold", 16)
    page.drawString(72, 540, HEAD)
    text(page, 510)
    page.save()
    assert headings(path) == [HEAD]
