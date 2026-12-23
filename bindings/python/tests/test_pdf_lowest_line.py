"""The number of a page right below its text, wherever the text ends."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"
# How many lines each page has: a page ends where its section ends.
FILLED = [30, 22, 27, 12, 25, 18, 24, 15]


def text(page, n, lines):
    page.setFont("Helvetica", 10)
    words = WORDS.split()
    for i in range(lines):
        line = " ".join(words[(5 * n + 7 * i + i * k + k * k) % len(words)] for k in range(9))
        page.drawString(72, 720 - 14 * i, f"The {line} goes to number {31 * n + i} now.")
    return 720 - 14 * lines


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


def numbers(doc):
    return [line for line in doc.content.splitlines() if line.strip().isdigit()]


@pytest.mark.parametrize("sides", [False, True])
def test_the_number_below_a_short_text_leaves(tmp_path, sides):
    path = tmp_path / "short.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    for n, lines in enumerate(FILLED, 1):
        y = text(page, n, lines)
        x = 306 if not sides else 72 if n % 2 else 530
        page.drawCentredString(x, y - 20, str(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert not numbers(doc)
    assert aside(doc) == [(n, str(n)) for n in range(1, 9)]
    assert doc.content.count(" now.") == sum(FILLED)


def test_the_last_numbers_of_lists_and_tables_stay(tmp_path):
    path = tmp_path / "lists.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    # The number of boats that each page counts, at one place across the sheet: it does not go up with the pages.
    counts = [7, 9, 8, 12, 10, 11, 5, 6]
    for n, (lines, count) in enumerate(zip(FILLED, counts, strict=True), 1):
        y = text(page, n, lines)
        page.drawCentredString(306, y - 20, str(count))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [int(line) for line in numbers(doc)] == counts
    assert not aside(doc)


def test_a_number_that_only_two_pages_have_stays(tmp_path):
    path = tmp_path / "two.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    for n, lines in enumerate(FILLED, 1):
        y = text(page, n, lines)
        if n in (4, 5):
            page.drawCentredString(306, y - 20, str(n - 3))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert numbers(doc) == ["1", "2"]
