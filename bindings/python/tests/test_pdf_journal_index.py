"""Compact volume and issue suffixes in alphabetical PDF indexes."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas


@pytest.mark.parametrize("sep", [":", ": ", " : "])
@pytest.mark.parametrize("dash", ["-", "–"])
def test_journal_entries_remain_separate(tmp_path, sep, dash):
    names = ["Almond", "Bamboo", "Cedar", "Fir", "Grass", "Holly", "Ivy", "Oak", "Pine"]
    lines = [f"{name} forest, {i + 3}({i + 1}){sep}{i + 15}{dash}{i + 19}" for i, name in enumerate(names)]
    path = tmp_path / "annual.pdf"
    canvas = Canvas(str(path), invariant=1)
    canvas.setFont("Times-Roman", 11)
    for i, line in enumerate(lines):
        canvas.drawString(72, 740 - 13 * i, line)
    canvas.save()
    assert [s for s in doctwill.load(path).content.splitlines() if s] == lines
