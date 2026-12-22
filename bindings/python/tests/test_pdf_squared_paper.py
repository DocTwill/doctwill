"""Slides and notes on squared paper: words run across its lines, as those of a table never do."""

import doctwill
from test_pdf_paint import canvas


def paper(page, step=8, box=(36, 756)):
    page.setLineWidth(0.5)
    page.setStrokeGray(0.9)
    page.grid(range(36, 577, step), range(*box, step))


def tables(path):
    return [
        text for _, kind, *_, text in doctwill.load(str(path))._compat_blocks(plain=True) if kind == "table"
    ]


def test_squared_paper_is_no_table(tmp_path):
    page = canvas(tmp_path / "paper.pdf")
    paper(page)
    page.setFont("Helvetica-Bold", 26)
    page.drawString(80, 640, "Rivers of the north")
    page.setFont("Helvetica", 14)
    page.drawString(80, 590, "Snow melts late and fills them in June")
    page.drawString(80, 566, "Most of the grain leaves by boat")
    page.save()
    text = doctwill.load(str(tmp_path / "paper.pdf")).content
    assert tables(tmp_path / "paper.pdf") == []
    assert "Rivers of the north" in text
    assert "Snow melts late and fills them in June" in text
    assert len(text) < 200


def test_fine_grid_with_its_words_between_the_rules_stays_a_table(tmp_path):
    page = canvas(tmp_path / "grid.pdf")
    page.setLineWidth(0.5)
    page.grid([72, 180, 252, 324], [600, 616, 632, 648])
    page.setFont("Helvetica", 9)
    for y, row in zip(
        [637, 621, 605], [("Port", "2025", "2026"), ("Bergen", "418", "431"), ("Narvik", "77", "82")]
    ):
        for x, value in zip([76, 184, 256], row):
            page.drawString(x, y, value)
    page.save()
    (table,) = tables(tmp_path / "grid.pdf")
    assert "| Bergen | 418 | 431 |" in table


def test_form_with_a_box_for_each_letter_keeps_its_boxes(tmp_path):
    page = canvas(tmp_path / "form.pdf")
    page.setLineWidth(0.5)
    page.grid(range(72, 72 + 18 * 9, 18), [600, 618, 636])
    page.setFont("Helvetica", 11)
    for y, word in [(622, "BERGEN"), (604, "NARVIK")]:
        for n, letter in enumerate(word):
            page.drawString(77 + 18 * n, y, letter)
    page.save()
    (table,) = tables(tmp_path / "form.pdf")
    assert "| B | E | R | G | E | N |" in table
