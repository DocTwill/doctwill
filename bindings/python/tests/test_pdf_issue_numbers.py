"""Numbers with a second one behind a stroke: that of a page and the count of all, a month, or a law."""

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


@pytest.mark.parametrize(("pages", "issue"), [(2, "05/2021"), (4, "05/2021"), (4, "1540/2014")])
def test_a_month_and_the_number_of_a_law_are_no_page_numbers(tmp_path, pages, issue):
    def each(page, n):
        if n == 1:
            page.setFont("Helvetica-Bold", 18)
            page.drawRightString(540, 740, "OPENINGS")
            page.setFont("Helvetica", 9)
            page.drawRightString(540, 722, issue)

    doc = draw(tmp_path / "issue.pdf", pages, each)
    assert issue in doc.content, aside(doc)


@pytest.mark.parametrize("first", [1, 241])
def test_page_numbers_with_a_count_leave(tmp_path, first):
    def each(page, n):
        page.setFont("Helvetica", 9)
        page.drawCentredString(306, 30, f"{first + n - 1}/{first + 7}")

    doc = draw(tmp_path / "count.pdf", 8, each)
    assert aside(doc) == [(n, f"{first + n - 1}/{first + 7}") for n in range(1, 9)]


def test_a_month_right_below_a_title_at_the_very_top(tmp_path):
    """The cover of an issue, where the title and the month stand in the margin of the sheet."""

    def each(page, n):
        if n == 1:
            page.setFont("Helvetica-Bold", 24)
            page.drawString(284, 765, "MEMBERSHIP")
            page.drawString(284, 740, "OPENINGS")
            page.setFont("Helvetica", 8)
            page.drawString(561, 733, "05/2021")

    doc = draw(tmp_path / "cover.pdf", 2, each)
    assert "05/2021" in doc.content, aside(doc)
