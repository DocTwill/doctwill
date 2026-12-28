import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas")


def aside(doc):
    return doc.metadata.get("page_furniture", [])


@pytest.mark.parametrize("pages", [4, 9])
def test_the_mark_of_a_scanner_on_pages_of_pictures(tmp_path, pages):
    page = canvas.Canvas(str(tmp_path / "mark.pdf"), pagesize=(595, 842))
    for _ in range(pages):
        page.rect(60, 60, 475, 720, fill=1)
        page.setFont("Helvetica", 12)
        page.drawString(20, 15, "Scanned with a small camera")
        page.showPage()
    page.save()
    doc = doctwill.load(tmp_path / "mark.pdf")
    assert doc.content.count("Scanned with a small camera") == 1
    assert len(aside(doc)) == pages - 1


@pytest.mark.parametrize("height", [400, 810])
def test_a_repeated_title_stays(tmp_path, height):
    path = tmp_path / "cards.pdf"
    page = canvas.Canvas(str(path), pagesize=(595, 842))
    for _ in range(6):
        page.drawString(40, height, "Equipment schedule")
        page.showPage()
    page.save()
    assert doctwill.load(path).content.count("Equipment schedule") == 6
