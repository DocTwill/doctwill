"""Two numbers in type of clearly different sizes are never one number."""

import doctwill
from test_pdf_paint import canvas

TEXT = [
    "The harbour of the lakes counts its boats at the end of each year,",
    "and the pilots write down how many of them are new and how many old.",
]


def page_of(path, draw):
    page = canvas(path)
    page.setFont("Helvetica", 9)
    for n, line in enumerate(TEXT):
        page.drawString(72, 700 - 11 * n, line)
    draw(page)
    page.save()
    return doctwill.load(path).content


def test_the_number_of_a_page_in_large_type_behind_another_number(tmp_path):
    def draw(page):
        page.setFont("Helvetica", 14)
        page.drawString(400, 760, "331 9003743")
        page.setFont("Helvetica", 42)
        page.drawString(400 + page.stringWidth("331 9003743", "Helvetica", 14) + 2, 757, "27")

    text = page_of(tmp_path / "head.pdf", draw)
    assert "900374327" not in text, text
    assert "9003743" in text


def test_digits_that_are_painted_one_by_one_are_one_number(tmp_path):
    def draw(page):
        x = 72
        for digit in "20 7382 9026".split()[1]:
            page.drawString(x, 640, digit)
            x += page.stringWidth(digit, "Helvetica", 9)

    assert "7382" in page_of(tmp_path / "digits.pdf", draw)
