"""The number of a page close to the words of its running line, on the outer side of left and right pages."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"
FOOT = "Harbour Union Annual Review 2003"
# An excerpt leaves pages out.
PAGES = [83, 84, 85, 86, 88, 89, 90, 92, 93, 94, 95]


def book(path, foot, pages=PAGES):
    page = canvas(str(path), pagesize=(612, 792))
    words = WORDS.split()
    for n, number in enumerate(pages, 1):
        page.setFont("Helvetica", 10)
        for i in range(36):
            line = " ".join(words[(5 * n + 7 * i + i * k + k * k) % len(words)] for k in range(9))
            page.drawString(72, 720 - 14 * i, f"The {line} goes to number {131 * n + i} now.")
        foot(page, number)
        page.showPage()
    page.save()
    return doctwill.load(path)


def outer(page, number, words=FOOT):
    """The words and the number at the outer edge, 5 points apart."""
    wide = page.stringWidth(str(number), "Helvetica-Bold", 8)
    long = page.stringWidth(words, "Helvetica", 8)
    left = number % 2 == 0
    page.setFont("Helvetica-Bold", 8)
    page.drawString(40 if left else 572 - wide, 24, str(number))
    page.setFont("Helvetica", 8)
    page.drawString(40 + wide + 5 if left else 572 - wide - 5 - long, 24, words)


def test_a_number_close_to_the_words_changes_sides(tmp_path):
    doc = book(tmp_path / "review.pdf", outer)
    # The first copy stays without its number.
    assert doc.content.count(FOOT) == 1
    aside = {line["page"]: line["text"] for line in doc.metadata["page_furniture"]}
    left = {n: number for n, number in enumerate(PAGES, 1) if n > 1}
    assert {n: aside[n] for n in left} == {
        n: f"{number} {FOOT}" if number % 2 == 0 else f"{FOOT} {number}" for n, number in left.items()
    }


def test_the_names_of_the_parties_beside_a_number_stay(tmp_path):
    """The same words with another number at their other end, which does not go up with the pages."""
    counts = [7, 3, 12, 5, 9, 4, 11, 8, 6, 2, 10]

    def foot(page, number):
        count = counts[PAGES.index(number)]
        page.setFont("Helvetica", 8)
        page.drawString(
            40, 24, f"{count} boats of the union" if number % 2 else f"boats of the union {count}"
        )

    doc = book(tmp_path / "counts.pdf", foot)
    assert doc.content.count("boats of the union") == len(PAGES)
