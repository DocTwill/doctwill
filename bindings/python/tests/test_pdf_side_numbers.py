"""Page numbers beside the body of a PDF, with fixed or alternating sides."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas")
WORDS = [
    "harbour",
    "crane",
    "anchor",
    "boat",
    "sail",
    "crew",
    "deck",
    "lamp",
    "mast",
    "rope",
    "wave",
    "tide",
    "quay",
    "pilot",
    "chart",
    "bell",
    "cargo",
]


def words(page, seed, count):
    return " ".join(WORDS[(page * 7 + seed * 5 + i * (3 + page % 3)) % len(WORDS)] for i in range(count))


def draw(path, pages, each, size=(595, 842), left=72, width=8):
    page = canvas.Canvas(str(path), pagesize=size)
    for n in range(1, pages + 1):
        page.setFont("Helvetica", 11)
        for i in range(24):
            page.drawString(
                left, size[1] - 130 - 23 * i, f"The {words(n, i, width)} number {n * 30 + i} is new."
            )
        each(page, n)
        page.showPage()
    page.save()
    return doctwill.load(path)


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


@pytest.mark.parametrize("sides", [False, True])
def test_numbers_at_half_height_beside_the_text(tmp_path, sides):
    def each(page, n):
        page.setFont("Helvetica", 10)
        page.drawString(28 if sides and n % 2 else 560, 428, str(n + 4))

    doc = draw(tmp_path / "side.pdf", 8, each)
    assert [text for _, text in aside(doc)] == [str(n + 4) for n in range(1, 9)]
    assert not any(line.strip() in {str(n + 4) for n in range(1, 9)} for line in doc.content.split("\n"))


def test_numbers_of_the_lines_of_a_page_stay(tmp_path):
    """Each page has the same ones."""

    def each(page, n):
        page.setFont("Helvetica", 10)
        for i in range(24):
            page.drawString(28, 842 - 130 - 23 * i, str(i + 1))

    assert not aside(draw(tmp_path / "lines.pdf", 8, each))


def test_the_number_of_the_only_question_of_a_page_stays(tmp_path):
    def each(page, n):
        page.setFont("Helvetica", 11)
        page.drawString(44, 842 - 130 - 23 * 10, str(n))

    doc = draw(tmp_path / "questions.pdf", 8, each, left=62)
    assert not aside(doc)
