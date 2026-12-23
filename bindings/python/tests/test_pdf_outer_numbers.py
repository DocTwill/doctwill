"""The number of a page alone in a margin, whatever lines stand above, below or beside it."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"


def words(n, i, count=9):
    all_ = WORDS.split()
    return " ".join(all_[(5 * n + 7 * i + i * k + k * k) % len(all_)] for k in range(count))


def book(path, pages, number, lines=47, top=740):
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, pages + 1):
        page.setFont("Helvetica", 10)
        for i in range(lines):
            page.drawString(90, top - 15 * i, f"The {words(n, i)} goes to number {131 * n + i} now.")
        page.setFont("Helvetica-Bold", 10)
        number(page, n)
        page.showPage()
    page.save()
    return doctwill.load(path)


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


def test_the_number_beside_the_last_line_of_the_text(tmp_path):
    def number(page, n):
        page.drawString(566, 50, str(n + 20))

    doc = book(tmp_path / "book.pdf", 9, number)
    assert aside(doc) == [(n, str(n + 20)) for n in range(1, 10)]
    assert doc.content.count("goes to number") == 9 * 47


def test_the_signs_of_notes_stay(tmp_path):
    """One note at the foot of each page: their signs count on at one place, as the numbers of pages do."""

    def number(page, n):
        page.setFont("Helvetica", 6)
        page.drawString(90, 63, str(n + 4))
        page.setFont("Helvetica", 8)
        page.drawString(95, 60, f"See the {words(n, 70, 5)} of the harbour.")

    doc = book(tmp_path / "notes.pdf", 9, number, lines=40)
    assert aside(doc) == []
    text = doc.content.replace("<sup>", "").replace("</sup>", "")
    assert all(f"{n + 4} See the" in text for n in range(1, 10))


def test_the_ranks_of_a_list_stay(tmp_path):
    """The first line of each page goes on from the last one before it."""

    def number(page, n):
        page.setFont("Helvetica", 10)
        page.drawString(90, 764, str(n))
        page.drawString(120, 764, f"{words(n, 60, 2)}")
        page.drawString(300, 764, f"{25 * n + 3} minutes")

    doc = book(tmp_path / "ranks.pdf", 9, number, lines=40, top=750)
    said = " ".join(doc.content.replace("|", " ").split())
    assert all(f"{n} {words(n, 60, 2)}" in said for n in range(1, 10)), aside(doc)


def test_the_numbers_of_paragraphs_stay(tmp_path):
    """They stand in the margin beside the first line of each paragraph, once at the same height on two pages."""
    at = [50, 65, 50, 50, 80, 65, 95, 50, 65]

    def number(page, n):
        page.drawString(566, at[n - 1], str(n + 20))

    doc = book(tmp_path / "decision.pdf", 9, number)
    assert aside(doc) == []
    said = doc.content.replace("*", "").split()
    assert all(str(n + 20) in said for n in range(1, 10))


@pytest.mark.parametrize("size", [10, 30])
def test_the_years_and_the_days_over_the_pages_stay(tmp_path, size):
    """A page for each year, and a diary with a page for each day in large type."""

    def number(page, n):
        page.setFont("Helvetica", 10)
        page.drawString(150, 764, f"On {words(n, 50, 4)}")
        page.setFont("Helvetica-Bold", size)
        page.drawString(90, 730, str(n + (2010 if size == 10 else 10)))

    doc = book(tmp_path / "days.pdf", 8, number, lines=40, top=690)
    assert aside(doc) == []


@pytest.mark.parametrize("step", [1, 2])
def test_the_numbers_of_notes_over_a_few_pages_stay(tmp_path, step):
    """Three pages begin with a note at the same place. All pages have their own numbers."""
    notes = [3 + step * i for i in range(3)]

    def number(page, n):
        page.setFont("Helvetica", 9)
        page.drawString(90, 770, "Notes of the harbour")
        page.drawRightString(540, 28, str(n + 60))
        if n in notes:
            page.setFont("Helvetica-Bold", 10)
            page.drawString(30, 700, str(n + 30))
            page.drawString(90, 700, words(n, 80, 3).title())

    doc = book(tmp_path / "notes.pdf", 10, number, lines=40, top=680)
    assert [text for _, text in aside(doc) if text.isdigit()] == [str(n + 60) for n in range(1, 11)]
    assert all(str(n + 30) in doc.content.replace("*", " ").split() for n in notes)


def test_a_paper_and_its_volume_have_numbers_of_their_own(tmp_path):
    def number(page, n):
        page.drawString(90, 770, str(n))
        page.drawRightString(540, 770, str(n + 208))

    doc = book(tmp_path / "volume.pdf", 9, number, lines=42, top=720)
    assert {text for _, text in aside(doc)} >= {
        text for n in range(1, 10) for text in (str(n), str(n + 208))
    } or all(f"{n} {n + 208}" in [text for _, text in aside(doc)] for n in range(1, 10))


@pytest.mark.parametrize("far", [5.8, 40])
def test_the_numbers_of_sheets_that_lie_askew_on_a_scanner(tmp_path, far):
    """Between two lines that the text layer of the scan spells anew on every page."""

    def number(page, n):
        by = [0, 1, -1, 0.6, -0.7, 0.9, -0.4, 0.2, -0.9, 0.5][n - 1] * far
        page.setFont("Helvetica", 10)
        page.drawString(90, 772 + by / 4, f"On {words(n, 50, 4)}")
        page.drawString(520 + by, 748 + by / 4, str(n + 96))
        page.drawString(90, 724 + by / 4, f"By {words(n, 60, 3)}")

    left = aside(book(tmp_path / "scan.pdf", 10, number, lines=30, top=660))
    assert len(left) >= 6 if far < 10 else not left
