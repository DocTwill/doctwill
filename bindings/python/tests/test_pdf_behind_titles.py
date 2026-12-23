"""Running lines behind a line that stays: the title of the page over them, or a table right below them."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"
CLASSES = ["PRODUCTION", "STANDARD", "OPEN", "CLASSIC", "REVOLVER"]


def words(n, i, count=11):
    known = WORDS.split()
    return " ".join(known[(5 * n + 7 * i + i * k + k * k) % len(known)] for k in range(count))


def draw(path, each, pages=10, lines=30):
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, pages + 1):
        page.setFont("Helvetica", 10)
        for i in range(lines):
            page.drawString(72, 660 - 16 * i, f"The {words(n, i)} number {31 * n + i} is new.")
        each(page, n)
        page.showPage()
    page.save()
    return doctwill.load(path)


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


def test_the_lines_of_all_pages_under_the_title_of_each_page(tmp_path):
    def each(page, n):
        page.setFont("Helvetica-Bold", 14)
        page.drawString(72, 750, f"{CLASSES[(n - 1) % 5]} -- Overall Results")
        page.setFont("Helvetica", 12)
        page.drawString(72, 735, "First round of the harbour cup")
        page.drawString(72, 720, "Printed on the evening of May 29")

    doc = draw(tmp_path / "results.pdf", each)
    assert doc.content.count("-- Overall Results") == 10
    assert doc.content.count("First round of the harbour cup") == 1, aside(doc)
    assert doc.content.count("Printed on the evening of May 29") == 1


def test_the_lines_of_a_firm_under_the_number_of_each_paper_stay(tmp_path):
    """Papers of one firm in one file. Each begins with its number, and is a paper of its own."""

    def each(page, n):
        page.setFont("Helvetica-Bold", 14)
        page.drawCentredString(306, 750, f"PROTOCOL No. {n}")
        page.setFont("Helvetica", 12)
        page.drawCentredString(306, 735, "Harbour Works and Sons")

    doc = draw(tmp_path / "papers.pdf", each)
    assert doc.content.count("PROTOCOL No.") == doc.content.count("Harbour Works and Sons") == 10


def test_the_same_part_on_every_page_keeps_its_title(tmp_path):
    """Each page describes another thing."""

    def each(page, n):
        page.setFont("Helvetica-Bold", 14)
        page.drawString(72, 750, f"{WORDS.split()[n].title()} for the harbour")
        page.setFont("Helvetica-Bold", 10)
        page.drawString(72, 730, "Features")
        page.setFont("Helvetica", 10)
        page.drawString(72, 712, f"Made of {words(n, 90, 5)}.")

    assert draw(tmp_path / "things.pdf", each).content.count("Features") == 10


@pytest.mark.parametrize("dates", [1, 2])
def test_the_date_and_the_title_of_a_print_over_a_table(tmp_path, dates):
    """A browser prints both right over the rows of the page. Two dates are the names of two columns."""

    def each(page, n):
        page.setFont("Helvetica", 8)
        page.drawString(40, 765, "27.05.2026")
        page.drawCentredString(330, 765, "Declarations of the harbour" if dates == 1 else "27.05.2025")
        page.setFont("Helvetica", 9)
        for i in range(45):
            page.drawString(40, 747 - 15 * i, f"{words(n, i, 2)} {31 * n + i}")
            page.drawCentredString(330, 747 - 15 * i, f"{words(n, i + 60, 3)} {17 * n + i}")

    doc = draw(tmp_path / "print.pdf", each, lines=0)
    assert doc.content.count("27.05.2026") == (1 if dates == 1 else 10), aside(doc)
