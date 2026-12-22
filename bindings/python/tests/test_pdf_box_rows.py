"""Boxes that stand apart from each other, in rows like the labels on a sheet."""

import doctwill
import pytest
from test_pdf_paint import canvas, rows

LABELS = [
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday"],
    ["Maths", "History", "Music", "Drawing", "Sport"],
    ["Bus 7", "Bus 12", "Bus 31", "Bus 44", "Bus 60"],
    ["Ribe", "Aarhus", "Odense", "Skagen", "Vejle"],
]


@pytest.mark.parametrize("gap", [4, 8, 14])
def test_rows_of_separate_boxes_are_read_from_the_top(tmp_path, gap):
    path = tmp_path / "labels.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 11)
    top = 700
    for row in LABELS:
        for column, name in enumerate(row):
            page.rect(72 + 95 * column, top - 36, 88, 36)
            page.drawString(78 + 95 * column, top - 22, name)
        top -= 36 + gap
    page.save()
    found = [[name for name in row if name] for row in rows(doctwill.load(path).content)]
    assert found == LABELS
