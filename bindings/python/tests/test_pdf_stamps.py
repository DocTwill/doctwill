"""Marks that a program prints on the sheets of a document."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas


WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"


def text(page, n, size=10):
    page.setFont("Helvetica", size)
    words = WORDS.split()
    for i in range(30):
        line = " ".join(words[(5 * n + 7 * i + i * k + k * k) % len(words)] for k in range(9))
        page.drawString(100, 700 - 16 * i, f"The {line} number {31 * n + i} is new.")


def slanted(page, words, x=150, y=200, size=60, angle=50):
    page.saveState()
    page.setFillGray(0.8)
    page.setFont("Helvetica", size)
    page.translate(x, y)
    page.rotate(angle)
    page.drawString(0, 0, words)
    page.restoreState()


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


@pytest.mark.parametrize("words", ["ONLY FOR REFERENCE", "DRAFT"])
def test_a_mark_across_every_page_stays_once(tmp_path, words):
    path = tmp_path / "draft.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, 7):
        slanted(page, words)
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count(words) == 1
    assert [n for n, line in aside(doc) if line == words] == [2, 3, 4, 5, 6]
    assert doc.content.count("is new.") == 180


def upright(page, words, x, y=250, size=8):
    page.saveState()
    page.translate(x, y)
    page.rotate(90)
    page.setFont("Helvetica", size)
    page.drawString(0, 0, words)
    page.restoreState()


@pytest.mark.parametrize("words", ["Downloaded from example.org on 9/15/2021", "Harbour papers, sheet {}"])
@pytest.mark.parametrize("side", ["left", "right", "outer"])
def test_a_line_up_the_side_of_every_page_stays_once(tmp_path, words, side):
    path = tmp_path / "side.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, 7):
        text(page, n)
        left = side == "left" or side == "outer" and n % 2 == 0
        upright(page, words.format(n), 30 if left else 590)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    start = words.split(" {}")[0]
    assert doc.content.count(start) == 1
    assert [n for n, line in aside(doc) if line.startswith(start)] == [2, 3, 4, 5, 6]


def test_two_lines_that_a_shop_stamps_on_every_page_stay_once(tmp_path):
    path = tmp_path / "shop.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    page.beginForm("stamp", 0, 0, 612, 792)
    upright(page, "Harbour Journal. Downloaded from www.example.org", 12)
    upright(page, "by the library on 02/09/15. For personal use only.", 21)
    page.endForm()
    for n in range(1, 7):
        text(page, n)
        page.doForm("stamp")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    for words in ("Downloaded from", "For personal use only."):
        assert doc.content.count(words) == 1
        assert [n for n, line in aside(doc) if words in line] == [2, 3, 4, 5, 6]


def test_a_chapter_has_its_own_name_at_the_side(tmp_path):
    path = tmp_path / "chapters.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, 13):
        text(page, n)
        upright(page, "Tides and currents" if n < 7 else "Ropes and sails", 590)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Tides and currents") == doc.content.count("Ropes and sails") == 1
    assert [n for n, _ in aside(doc)] == [2, 3, 4, 5, 6, 8, 9, 10, 11, 12]


def test_a_ribbon_that_says_something_of_its_page_stays(tmp_path):
    path = tmp_path / "ribbons.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    kinds = ["bought", "sold", "bought", "bought", "sold", "bought", "bought", "bought", "sold", "bought"]
    for n, kind in enumerate(kinds, 1):
        text(page, n)
        upright(page, f"This boat was {kind}", 590)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("This boat was") == len(kinds)


def test_the_labels_of_charts_stay(tmp_path):
    path = tmp_path / "charts.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, 5):
        text(page, n)
        page.setFont("Helvetica", 8)
        for i in range(5):
            page.drawString(72, 60 + 20 * i, str(20 * i))
        page.saveState()
        page.translate(64, 70)
        page.rotate(90)
        page.drawString(0, 0, "Boats per hour")
        page.restoreState()
        for i, month in enumerate(["January", "February", "March"]):
            slanted(page, month, x=150 + 60 * i, y=30, size=8, angle=45)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [doc.content.count(words) for words in ("Boats per hour", "January", "February", "March")] == [
        4
    ] * 4


def test_different_marks_stay(tmp_path):
    path = tmp_path / "kinds.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    for n, words in enumerate(["DRAFT", "FINAL", "COPY", "VOID"], 1):
        slanted(page, words)
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert all(doc.content.count(words) == 1 for words in ("DRAFT", "FINAL", "COPY", "VOID"))
