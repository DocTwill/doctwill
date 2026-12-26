"""Displayed equations keep their order without requesting LaTeX."""

import re

import doctwill
import pytest
from made_formulas import Sheet, pdf
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import page

TOP = "These are the equations we solve in this example."
BOTTOM = "The next paragraph says which terms were measured in the experiment."


def visible(text):
    return " ".join(re.sub("</?su[bp]>", "", text).split())


@pytest.mark.parametrize("above,below", [("a", "b"), ("1", "2"), ("23", "4"), ("1", "234")])
@pytest.mark.parametrize("number", [None, "3"])
def test_a_displayed_fraction_stays_with_its_equation(tmp_path, above, below, number):
    form = rf"S = \frac{{{above}}}{{{below}}}"
    sheet = Sheet().lines(700, TOP).display(640, form, number).lines(580, BOTTOM)
    path = pdf(tmp_path / "terms.pdf", sheet)
    doc = doctwill.load(path)
    expected = f"S = {above}/{below}"
    assert expected in doc.content and not doc.tables
    assert TOP in doc.content and BOTTOM in doc.content
    assert doc.content.count(above + "/" + below) == 1
    assert "math" not in doc.metadata
    latex = doctwill.load(path, math="latex").content
    if number is None:
        assert form in latex
    else:
        assert f"({number})" in doc.content and f"({number})" in latex
        assert TOP in latex and BOTTOM in latex
    (item,) = doctwill.ingest(path)
    assert expected in "\n".join(p["text"] for p in item.chunks)


@pytest.mark.parametrize("width", [12, 24, 40])
@pytest.mark.parametrize("rows", [3, 5])
def test_each_aligned_equation_is_read_as_one_line(tmp_path, rows, width):
    sheet = Sheet().lines(730, TOP)
    for j in range(rows):
        sheet.math(182, 700 - 17 * j, "x_" + str(j + 1))
        sheet.math(192 + width, 700 - 17 * j, "=")
        sheet.math(202 + 2 * width, 700 - 17 * j, "a_" + str(j + 1) + " + b")
    sheet.lines(550, BOTTOM)
    path = pdf(tmp_path / "rows.pdf", sheet)
    doc = doctwill.load(path)
    assert not doc.tables
    lines = [visible(s) for s in doc.content.splitlines() if "=" in s]
    assert lines == [f"x{k} = a{k} + b" for k in range(1, rows + 1)]
    assert TOP in doc.content and BOTTOM in doc.content


@pytest.mark.parametrize("mark", ["(", "[", "{"])
def test_a_large_bracket_painted_in_parts_is_one_sign(tmp_path, mark):
    glyphs = {"(": "⎛⎜⎝", "[": "⎡⎢⎣", "{": "⎧⎨⎩"}[mark]
    names = "".join(f"<{65 + i:02X}><{ord(c):04X}>" for i, c in enumerate(glyphs))
    table = stream(to_unicode(f"3 beginbfchar {names} endbfchar".encode()))
    font = b"/Subtype/Type1/BaseFont/CMEX10/FirstChar 65/LastChar 67/Widths[600 600 600]/ToUnicode 7 0 R"
    shown = b"1 0 0 1 102 400 Tm (A) Tj 0 -14 Td (B) Tj 0 -14 Td (C) Tj"
    shown += b" /Plain 12 Tf 1 0 0 1 120 395 Tm (x = a + b) Tj 0 -18 Td (y = c + d) Tj"
    doc = doctwill.load(page(tmp_path / "stack.pdf", font, shown, {7: table}))
    assert doc.content.count(mark) == 1 and not any(c in doc.content for c in glyphs)
    assert "x = a + b" in doc.content and "y = c + d" in doc.content


def test_two_numbers_in_a_column_need_a_printed_bar(tmp_path):
    sheet = Sheet().lines(700, TOP)
    sheet.math(180, 650, "x =")
    sheet.math(202, 657, "1")
    sheet.math(202, 643, "2")
    doc = doctwill.load(pdf(tmp_path / "near.pdf", sheet))
    assert "1/2" not in doc.content
