"""Headings that hold more than their own words."""

import doctwill
from test_pdf_paint import canvas
from test_pdf_section_numbers import BODY, headings


def text(page, y, *, x=72, size=11):
    page.setFont("Helvetica", size)
    for line in BODY * 2:
        page.drawString(x, y, line)
        y -= 14
    return y - 20


def test_a_heading_ends_with_its_line(tmp_path):
    """The text right below it is a paragraph of its own."""
    path = tmp_path / "ends.pdf"
    page = canvas(path)
    y = text(page, 740)
    page.setFont("Helvetica-Bold", 16)
    page.addLiteral(f"BT 1 0 0 1 72 {y} Tm [(Nets) -6000 (and ropes)] TJ ET")
    text(page, y - 30)
    page.save()
    assert headings(path) == ["Nets and ropes"]
    assert [block["kind"] for block in doctwill.load(path).blocks] == ["text", "heading", "text"]
