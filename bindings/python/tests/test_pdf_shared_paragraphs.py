"""Notices printed into one file, one on each page: the paragraph that all of them have stays in each."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

NAMES = ["Berg", "Dahl", "Lund", "Holm", "Vik", "Strand", "Moe", "Lie"]
LINES = [
    "We hereby confirm that the place of the boat in the harbour is kept for this year,",
    "that the pier was mended in the spring, and that the lamps on it are new. The keeper",
    "of the pier has the keys of the gate, the list of the places and the book of the rules,",
    "which anybody can read in the office each morning but Sunday. Who leaves the harbour",
    "for longer than a month tells the keeper of the pier before the first day of it.",
]


def notices(path, lines, face="Helvetica", pages=6):
    page = canvas(str(path), pagesize=(595, 842))
    for n in range(pages):
        page.setFont("Helvetica-Bold", 12)
        page.drawString(72, 780, "HARBOUR OFFICE")
        page.setFont("Helvetica", 11)
        page.drawString(72, 755, "4 May 2031")
        page.setFont(face, 11)
        for i, line in enumerate(lines):
            page.drawString(72, 730 - 15 * i, line)
        page.setFont("Helvetica", 11)
        last = 730 - 15 * len(lines) - 5
        page.drawString(
            72, last, f"Your boat {NAMES[n]} lies at berth {22 + 7 * n} and owes {42 + 13 * n} crowns."
        )
        page.drawString(72, last - 25, "With kind regards")
        page.showPage()
    page.save()
    return doctwill.load(path)


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


@pytest.mark.parametrize("count", [1, 2, 3, 5])
@pytest.mark.parametrize("face", ["Helvetica", "Helvetica-Bold"])
def test_a_paragraph_that_all_notices_have_stays_in_each(tmp_path, count, face):
    doc = notices(tmp_path / "notices.pdf", LINES[:count], face)
    text = " ".join(doc.content.replace("*", "").split())
    assert [text.count(line) for line in LINES[:count]] == [6] * count, aside(doc)


def test_a_common_paragraph_in_a_narrow_column_stays(tmp_path):
    lines = ["The place of the boat is kept", "for this year. The keeper of", "the pier has the keys."]
    doc = notices(tmp_path / "narrow.pdf", lines)
    text = " ".join(doc.content.replace("*", "").split())
    assert text.count("for this year. The keeper of") == 6, aside(doc)
