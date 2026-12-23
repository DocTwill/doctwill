"""Which words an area with a link is meant for."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas
TO = "https://example.org/list"


def test_the_area_of_a_picture_that_reaches_into_a_title(tmp_path):
    path = tmp_path / "picture.pdf"
    page = canvas(str(path), pagesize=(720, 540))
    page.setFont("Helvetica-Bold", 28)
    page.drawString(40, 482, "LAMP OF THE LAST GENERATION")
    page.rect(320, 60, 380, 420, fill=1)
    page.linkURL(TO, (312, 60, 700, 497), relative=0, thickness=0)
    page.setFont("Helvetica", 12)
    for i in range(12):
        page.drawString(40, 420 - 20 * i, f"Line {i} of the text beside the picture says more.")
    page.save()
    assert "](" not in doctwill.load(path).content


def test_the_lines_of_a_paragraph_that_is_a_link(tmp_path):
    path = tmp_path / "paragraph.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    page.setFont("Helvetica", 12)
    page.drawString(72, 740, "Before you leave the harbour, read what follows.")
    for i, line in enumerate(
        ["The price list of the harbour for boats", "with two masts and for", "all others"]
    ):
        page.drawString(72, 700 - 15 * i, line)
    page.linkURL(TO, (70, 666, 310, 711), relative=0, thickness=0)
    page.save()
    text = doctwill.load(path).content
    linked = text[text.index("[") + 1 : text.index("](")]
    assert linked.split()[:4] == ["The", "price", "list", "of"] and linked.split()[-1] == "others"


@pytest.mark.parametrize("high", [14, 200])
def test_some_words_of_a_line_under_a_high_area(tmp_path, high):
    """Some programs draw the area of a few words far higher than their line."""
    path = tmp_path / "words.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    page.setFont("Helvetica", 12)
    page.drawString(72, 400, "The rules of the harbour are long, and the rules of the harbour are old.")
    before, words = "Read the rules of the harbour or ", "the rules of the harbour"
    page.drawString(72, 700, f"{before}{words} once more.")
    left, wide = (page.stringWidth(text, "Helvetica", 12) for text in (before, words))
    page.linkURL(TO, (72 + left, 697, 72 + left + wide, 697 + high), relative=0, thickness=0)
    page.save()
    assert f"{before}[{words}]({TO}) once more." in doctwill.load(path).content


def test_the_area_of_a_headline_and_its_picture(tmp_path):
    path = tmp_path / "headline.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    page.setFont("Helvetica-Bold", 16)
    page.drawString(72, 700, "Who follows the ships")
    page.rect(72, 480, 220, 200, fill=1)
    page.linkURL(TO, (70, 478, 300, 709.5), relative=0, thickness=0)
    page.setFont("Helvetica", 11)
    page.drawString(72, 440, "Below the picture the story of the harbour begins.")
    page.save()
    assert f"[Who follows the ships]({TO})" in doctwill.load(path).content
