"""The lower edge of an incomplete grid."""

import doctwill
import pytest
from test_pdf_paint import canvas, rows


def open_bottom(path, *, tall=False, aside=None):
    page = canvas(path)
    page.setFont("Helvetica", 9)
    top, step = 686, 30 if tall else 18
    cells = [[f"Storage {i}", str(11 + i), f"{22 + i}.50"] for i in range(12)]
    for i in range(len(cells)):
        page.line(60, top - step * i, 420, top - step * i)
    for x in [60, 200, 310, 420]:
        page.line(x, top, x, top - step * (len(cells) - 1))
    for i, row in enumerate(cells):
        bottom = i == len(cells) - 1
        y = top - 13 - step * i
        if bottom and aside == "note":
            page.drawString(66, y, "The total includes delivery, handling and taxes.")
            break
        if bottom and aside == "offset":
            y -= 7
        for x, word in zip([66, 206, 316], row, strict=True):
            page.drawString(x, y, word)
        if tall:
            page.drawString(66, y - 11, "including supplies")
            row[0] += " including supplies"
    page.save()
    return doctwill.load(path, include_table_cells=True), cells


@pytest.mark.parametrize("tall", [False, True])
def test_the_last_matching_row_belongs_to_the_frame(tmp_path, tall):
    doc, expected = open_bottom(tmp_path / "bottom.pdf", tall=tall)
    assert rows(doc.content) == expected
    (table,) = doc.tables
    assert table["rows"] == 12
    assert [cell["text"] for cell in table["cells"] if cell["row"] == 12] == expected[-1]
    assert doc.content.count(expected[-1][0]) == 1


@pytest.mark.parametrize("aside", ["note", "offset"])
def test_a_note_or_more_distant_line_stays_outside_the_grid(tmp_path, aside):
    doc, expected = open_bottom(tmp_path / "bottom.pdf", aside=aside)
    assert rows(doc.content) == expected[:-1]
    text = "The total includes" if aside == "note" else expected[-1][0]
    assert doc.content.count(text) == 1
    assert doc.content.index(text) > doc.content.index(expected[-2][0])
