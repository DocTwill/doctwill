"""Clip vertical advances on the column axis (ISO 32000-1 §9.7.4.3)."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import composite, page


@pytest.mark.parametrize(
    "x, y, direction, expected",
    [
        (40, 380, -1000, "あいうあいう"),
        (40, 380, 1000, "あいうあいう"),
        # The first two letters lie beyond the edge of the page.
        (40, 530, -1000, "うあいう"),
        (40, -30, 1000, "うあいう"),
        (40, -30, -1000, ""),
        (40, 530, 1000, ""),
        (-35, 380, 1000, ""),
        (450, 380, -1000, ""),
    ],
)
def test_vertical_advance_is_not_a_horizontal_extent(tmp_path, x, y, direction, expected):
    font = composite(extra=b"/ToUnicode 7 0 R", descriptor=b"/DW2 [880 %d]" % direction)
    font = font.replace(b"Identity-H", b"Identity-V")
    cmap = to_unicode(b"1 beginbfrange\n<0001> <0006> <3041>\nendbfrange", width=2)
    draw = b"1 0 0 1 %d %d Tm <000200040006000200040006> Tj" % (x, y)
    doc = doctwill.load(page(tmp_path / "vertical.pdf", font, draw, {7: stream(cmap)}))
    assert doc.content.strip() == expected
