"""Running lines of which one part changes: what a page before says is not said again beside it."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"
CHAPTERS = ["Boats and quays", "Lamps at night", "Pilots of the bay"]


def words(n, i, count=11):
    known = WORDS.split()
    return " ".join(known[(5 * n + 7 * i + i * k + k * k) % len(known)] for k in range(count))


def draw(path, each, pages=12):
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, pages + 1):
        page.setFont("Helvetica", 10)
        for i in range(30):
            page.drawString(72, 660 - 16 * i, f"The {words(n, i)} number {31 * n + i} is new.")
        page.setFont("Helvetica", 8)
        each(page, n)
        page.showPage()
    page.save()
    return doctwill.load(path)


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


def test_the_title_of_a_book_stands_once_beside_its_chapters(tmp_path):
    def each(page, n):
        page.drawString(72, 750, "Harbour Medicine")
        page.drawRightString(540, 750, CHAPTERS[(n - 1) // 4])
        page.drawCentredString(306, 30, str(n))

    doc = draw(tmp_path / "book.pdf", each)
    assert doc.content.count("Harbour Medicine") == 1
    assert [doc.content.count(title) for title in CHAPTERS] == [1, 1, 1]
    assert {n for n, text in aside(doc) if "Harbour Medicine" in text} == set(range(2, 13))


def test_a_label_stays_with_each_of_its_values(tmp_path):
    def each(page, n):
        page.drawString(72, 750, "Name of the boat:")
        page.drawString(300, 750, ["Gull", "Tern", "Heron"][(n - 1) // 4])
        page.drawCentredString(306, 30, str(n))

    doc = draw(tmp_path / "forms.pdf", each)
    assert doc.content.count("Name of the boat:") == 3
    assert [doc.content.count(name) for name in ("Gull", "Tern", "Heron")] == [1, 1, 1]


def test_the_time_of_a_second_print_beside_the_same_firm(tmp_path):
    """Two prints in one file: the second one begins with page 1 of its own, at another time."""

    def each(page, n):
        first = n <= 7
        page.drawString(72, 40, "Results by Harbour Data (c) 2003")
        page.drawString(72, 30, "www.harbour.example")
        page.drawRightString(540, 40, f"Page {n if first else n - 7} of {7 if first else 5}")
        page.drawRightString(540, 30, "Sat 26.06.2021 19:03" if first else "Sat 26.06.2021 19:05")

    doc = draw(tmp_path / "results.pdf", each)
    assert doc.content.count("Harbour Data") == doc.content.count("www.harbour.example") == 1
