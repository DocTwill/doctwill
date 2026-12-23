"""The number of a page with its word, between other lines of its margin, and in the digits of other scripts."""

import doctwill
import pytest
from test_pdf_words import FONT, stream, write

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"


def words(n, i, count=9):
    all_ = WORDS.split()
    return " ".join(all_[(5 * n + 7 * i + i * k + k * k) % len(all_)] for k in range(count))


def draw(path, pages, each):
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, pages + 1):
        page.setFont("Helvetica", 10)
        for i in range(30):
            page.drawString(72, 640 - 14 * i, f"The {words(n, i)} goes to number {131 * n + i} now.")
        each(page, n)
        page.showPage()
    page.save()
    return doctwill.load(path)


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


@pytest.mark.parametrize("said", ["Page {} of 7", "Pág. {} de 7", "Seite {} von 7", "Page: {} / 7"])
def test_the_number_and_the_count_of_the_pages_between_other_words(tmp_path, said):
    def each(page, n):
        # The lines of a letterhead that a scan reads anew on every page.
        page.drawString(72, 748, f"MINISTRY {words(n, 40, 3)}")
        page.drawString(430, 734, said.format(n))
        page.drawString(72, 720, f"DIRECTIVE {words(n, 41, 4)}")

    doc = draw(tmp_path / "directive.pdf", 7, each)
    assert [line for line in aside(doc) if any(c.isdigit() for c in line[1])] == [
        (n, said.format(n)) for n in range(1, 8)
    ]
    assert said.split()[0] not in doc.content
    assert doc.content.count("MINISTRY") == doc.content.count("DIRECTIVE") == 7


def test_a_number_that_counts_on_with_its_word_between_other_words(tmp_path):
    def each(page, n):
        page.drawString(72, 748, f"Report on {words(n, 40, 3)}")
        page.drawString(500, 734, f"Page {n + 30}")
        page.drawString(72, 720, f"Opinion about {words(n, 41, 4)}")

    doc = draw(tmp_path / "opinion.pdf", 6, each)
    assert aside(doc) == [(n, f"Page {n + 30}") for n in range(1, 7)]
    assert "Page" not in doc.content


def test_pages_that_the_text_speaks_of_stay(tmp_path):
    forms = [3, 1, 4, 2, 6, 5]

    def each(page, n):
        page.drawString(72, 748, f"Report on {words(n, 40, 3)}")
        # The page of another document, and one in a sentence.
        page.drawString(400, 734, f"Page {forms[n - 1]} of 12")
        page.drawString(72, 720, f"The harbour is on page {n} of 6")

    doc = draw(tmp_path / "forms.pdf", 6, each)
    assert [doc.content.count(f"Page {n} of 12") for n in range(1, 7)] == [1] * 6
    assert [doc.content.count(f"The harbour is on page {n} of 6") for n in range(1, 7)] == [1] * 6


@pytest.mark.parametrize("zero", ["0", "٠", "۰", "०", "๐", "０"])
@pytest.mark.parametrize(("y", "count"), [(740, 12), (64, 44)])
def test_page_numbers_in_the_digits_of_other_scripts_leave(tmp_path, zero, y, count):
    """Over the text, and right below its last line."""
    path = tmp_path / "book.pdf"
    codes = b"1 begincodespacerange <00> <FF> endcodespacerange 1 beginbfrange <30> <39> <%04X> endbfrange"
    leaves = range(3, 8)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[%s]/Count %d>>" % (b" ".join(b"%d 0 R" % n for n in leaves), len(leaves)),
        20: FONT,
        21: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/ToUnicode 22 0 R>>",
        22: stream(b"begincmap " + codes % ord(zero) + b" endcmap"),
    }
    for n in leaves:
        text = "".join(
            f"1 0 0 1 72 {680 - 14 * i} Tm (Line {i} of leaf {n}: {words(n, i)}) Tj " for i in range(count)
        )
        number = f"/F2 10 Tf 1 0 0 1 300 {y} Tm ({95 + n}) Tj"
        objects[n] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R"
            b"/Resources<</Font<</F1 20 0 R/F2 21 0 R>>>>>>" % (n + 5)
        )
        objects[n + 5] = stream(f"BT /F1 10 Tf {text}{number} ET".encode())
    doc = doctwill.load(write(path, objects))
    said = ["".join(chr(ord(zero) + int(c)) for c in str(95 + n)) for n in leaves]
    assert aside(doc) == list(enumerate(said, 1))
    assert not any(line.strip() in said for line in doc.content.splitlines())
    assert doc.content.count("Line 11 of leaf") == len(leaves)
