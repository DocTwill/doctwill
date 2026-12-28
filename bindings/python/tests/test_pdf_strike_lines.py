import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas")


def sample(tmp_path, offset, style="line", text="Retired", case=""):
    path = tmp_path / "revisions.pdf"
    pdf = canvas.Canvas(str(path))
    pdf.setFont("Helvetica", 12)
    pdf.drawString(60, 600, text)
    pdf.drawString(160, 600, "Current")
    width = pdf.stringWidth(text, "Helvetica", 12)
    if case == "long":
        width *= 3
    if case == "white":
        pdf.setStrokeColorRGB(1, 1, 1)
    if case == "link":
        pdf.linkURL("https://example.org", (60, 594, 60 + width, 616))
    if case == "repeat":
        pdf.drawString(60, 540, text)
    if case == "grid":
        pdf.line(60, 500, 60, 660)
    if style == "line":
        pdf.line(60, 600 + offset, 60 + width, 600 + offset)
    else:
        pdf.rect(60, 600 + offset - 0.4, width, 0.8, stroke=0, fill=1)
    pdf.save()
    return path


@pytest.mark.parametrize("style", ["line", "box"])
def test_the_old_price_is_crossed_out(tmp_path, style):
    path = sample(tmp_path, 3.6, style, "34.90")
    doc = doctwill.load(path)
    assert "~~34.90~~" in doc.content and "~~Current" not in doc.content
    assert "<del>34.90</del>" in doctwill.convert(path, to="html")


@pytest.mark.parametrize("case", ["long", "white", "repeat", "grid"])
def test_other_rules_leave_the_text_alone(tmp_path, case):
    assert "~~" not in doctwill.load(sample(tmp_path, 3.6, case=case)).content
