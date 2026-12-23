"""Dates in the heads and feet of pages: what they say stands in the text once."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"


def words(n, i, count=11):
    known = WORDS.split()
    return " ".join(known[(5 * n + 7 * i + i * k + k * k) % len(known)] for k in range(count))


def draw(path, pages, each):
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, pages + 1):
        page.setFont("Helvetica", 10)
        for i in range(30):
            page.drawString(72, 660 - 16 * i, f"The {words(n, i)} number {31 * n + i} is new.")
        each(page, n)
        page.showPage()
    page.save()
    return doctwill.load(path)


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


@pytest.mark.parametrize("pages", [2, 3])
@pytest.mark.parametrize("date", ["29-07-21", "7/29/2021", "2021"])
def test_a_date_beside_the_words_of_the_title_stays_once(tmp_path, date, pages):
    """The page as a browser prints it: the title says the words of the head, but not its date."""

    def each(page, n):
        page.setFont("Helvetica", 7)
        page.drawString(72, 745, date)
        page.drawCentredString(306, 745, f"{n}/{pages}")
        page.drawRightString(540, 745, "Hours of the harbour")
        if n == 1:
            page.setFont("Helvetica-Bold", 14)
            page.drawString(72, 700, "Hours of the harbour")

    doc = draw(tmp_path / "hours.pdf", pages, each)
    assert doc.content.count(date) == 1, aside(doc)
    assert {n for n, text in aside(doc) if date in text} == set(range(2, pages + 1))
