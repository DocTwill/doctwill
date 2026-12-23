"""Running lines of a page that is a part of a larger sheet: a reader sees what the crop box shows."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"


@pytest.mark.parametrize("cut", [True, False])
def test_the_margins_are_those_of_the_part_that_is_shown(tmp_path, cut):
    path = tmp_path / "book.pdf"
    # The page stands in the middle of a sheet that is much larger.
    left, foot, right, top = 200, 400, 600, 960
    size = (800, 1400) if cut else (right, top)
    page = canvas(str(path), pagesize=size)
    words = WORDS.split()
    for n in range(1, 9):
        page.setCropBox((left, foot, right, top))
        page.setFont("Helvetica", 9)
        for i in range(34):
            line = " ".join(words[(5 * n + 7 * i + i * k + k * k) % len(words)] for k in range(8))
            page.drawString(left + 40, top - 75 - 13 * i, f"The {line} by {131 * n + i}.")
        page.drawString(left + 40, top - 40, f"Tides, volume {n // 4 + 1}")
        page.drawString(left + 200, foot + 24, str(n + 30))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    aside = [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]
    assert [line for line in aside if line[1].isdigit()] == [(n, str(n + 30)) for n in range(1, 9)]
    assert doc.content.count("Tides, volume") <= 3
    assert not any(line.strip().isdigit() for line in doc.content.splitlines())
