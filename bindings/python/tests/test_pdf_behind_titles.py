"""Running lines behind a line that stays: the title of the page over them, or a table right below them."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"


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


@pytest.mark.parametrize(
    "first", ["Dear Ms {},", "Dear Ms {}, we write to you about the place of your boat, and"]
)
def test_serial_letters_keep_the_paragraph_that_all_of_them_have(tmp_path, first):
    """It stands below a line of their own at the head of the page, but it is no running head."""
    text = [
        "thank you for keeping your boat at the third pier this year. The price of a place",
        "goes up by four percent from the first of May on, because the pier was mended",
        "and the lamps are new. Please pay the sum below before the end of April.",
    ]
    names = ["Berg", "Dahl", "Lund", "Holm", "Vik", "Moe"]

    def each(page, n):
        page.setFont("Helvetica", 11)
        for i, line in enumerate([first.format(names[n - 1]), *text]):
            page.drawString(72, 720 - 16 * i - (12 if i and first.endswith("},") else 0), line)
        for i, line in enumerate(
            [f"Boat {n + 2}, length {n + 5} metres: {293 + 17 * n}.00", f"Number {4093 + 7 * n}."]
        ):
            page.drawString(72, 620 - 30 * i, line)

    doc = draw(tmp_path / "letters.pdf", each, pages=6, lines=0)
    assert doc.content.count("goes up by four") == 6, aside(doc)
