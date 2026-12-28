"""Repeated small dots and squares at the start of aligned text lines."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas


@pytest.mark.parametrize("shape", ["square", "circle", "scatter", "outlined", "legend", "far"])
def test_matching_drawn_bullets(tmp_path, shape):
    path = tmp_path / "tools.pdf"
    c = Canvas(str(path), invariant=1)
    c.setFont("Helvetica", 12)
    phrases = ["Wash the filter", "Fit a new gasket", "Close the case"]
    for i, phrase in enumerate(phrases):
        y = 690 - 20 * i
        x = 76 + (i * 8 if shape == "scatter" else 0)
        if shape == "legend":
            c.setFillColorRGB(i / 2, 0.5, 0.5)
        if shape == "circle":
            c.circle(x, y + 4, 2.2, fill=1, stroke=0)
        else:
            c.rect(x - 2, y + 2, 4, 4, fill=shape != "outlined", stroke=shape == "outlined")
        c.setFillColorRGB(0, 0, 0)
        c.drawString(155 if shape == "far" else 91, y, phrase)
    c.save()
    text = doctwill.load(path).content
    assert text.count("- ") == (3 if shape in ("square", "circle") else 0), text
    assert all(text.count(phrase) == 1 for phrase in phrases)
