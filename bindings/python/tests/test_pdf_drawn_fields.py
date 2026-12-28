"""Only long blank lines following labels establish a form."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas


@pytest.mark.parametrize("shape", ["line", "box", "rule", "filled", "grid"])
def test_field_lines_distinguish_checkboxes_from_bullets(tmp_path, shape):
    path = tmp_path / "choices.pdf"
    canvas = Canvas(str(path), invariant=1)
    canvas.setFont("Helvetica", 12)
    for i, label in enumerate(["Department:", "Recipient:", "Location:"]):
        y = 740 - i * 30
        canvas.drawString(72, y, label)
        if shape == "box":
            canvas.rect(151, y - 2, 175, 1, fill=1, stroke=0)
        elif shape == "rule":
            canvas.line(72, y - 4, 420, y - 4)
        else:
            canvas.line(151, y - 2, 326, y - 2)
        if shape == "filled":
            canvas.drawString(160, y, "Already supplied")
        if shape == "grid":
            canvas.line(151, y - 2, 151, y + 28)
            canvas.line(326, y - 2, 326, y + 28)
    for i, label in enumerate(["Delivery", "Collection", "Storage"]):
        canvas.drawString(72, 590 - i * 20, "❏  " + label)
    canvas.save()
    doc = doctwill.load(path)
    assert doc.content.count("□") == (3 if shape in ("line", "box") else 0), doc.content
    assert doc.content.count("Delivery") == 1
